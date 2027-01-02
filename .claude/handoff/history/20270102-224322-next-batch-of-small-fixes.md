# S102, S104 and S105 are on master; next = agree on a batch of small fixes, the link security bug first

## What to know first
- **Nothing is ordered and nothing runs.** The user wanted this handoff first and to talk about the next batch after it (「일단 핸드오프하고 얘기하는게 좋겠지?」). Show the proposal below, take their choice, start only on their word.
- The user confirmed that small things are collected and fixed in one go (「그냥 모왔다 한꺼번에 수정해야될듯.」). The branch for it exists; its only commit is a docs commit.
- **The shared tooltip (T-391) belongs to the session "리펙토링"** (wt3, `v0.5.0/feat/terminal-slot`), which noted it as its next work. It also works on TabBar.tsx and TitleRow.tsx (the top bar keeps its size when zoomed): do not touch those without asking it.
- Speak plainly, answer the question asked, one question at a time; the user likes a picture of a screen question (real screen beside the proposal) and asks "is that the custom?" first. Look up `docs/conventions/ui-rules.md` and `ui-conventions.md` (now up to C86, rules R60) before offering a choice.
- The repository is public: made-up names, no accounts, no home paths.

## One-line status · next first action
- Status: three topics merged and confirmed by the user on their QA pages; on a fresh branch for the next batch.
- **Next: propose the batch and ask whether to start.** Proposed to the user in the last answer, not answered yet:
  1. **T-376, security, first:** a click on a link in an agent's answer replaces the app's page by that site. Read from code only, never tried in the app: reproduce it before fixing. Cure in the item (default browser, http and https only; a guard so that only the app's own origin loads, for every window).
  2. T-367: a preset that cannot be read does not open and its row shows "Show in library" (decided; picture `docs/process/S105-graph-and-window-bugs/broken-preset-row.html`, C86).
  3. T-395, the rest: page commands with an id that is gone answer INTERNAL.
  4. T-397: with the daemon down the settings window goes on showing a PC as "Connected".
  5. T-359: a rename in the agent tree whose row is scrolled out of view: Esc does nothing, a click elsewhere saves.
  6. T-372: what the lines of a failed Stop say, and that they stay.
  Before the start: 4 and 6 change what is seen, check them for a decision the user must take. A new number is needed (S105 was the last one used here; measure by `docs/workflow/branch-commit.md`).
- The tracking list has 221 rows (rough count by their status text: 80 or so can start or are topics of their own, 50 or so wait for the user, 60 or so are deferred, about 20 are only watched). The user asked whether it is tidied; told: this session's part yes, the whole list no.

## Repo state (measured 20270102-224322; the handoff commit follows)
- I:/Engram/apps/engram-dashboard-wt2, branch `v0.5.0/fix/collected-small-fixes` at 669303905, cut from master 49523a301; 1 ahead of origin/master, 0 behind; against its own origin 0 ahead, 0 behind. Tracked changes: 0. Untracked: about 168 entries, old, of several sessions, and bindings/: leave them out of commits.
- Merged today: S102 (5c1168338), S104 (802a60e06), S105 (49523a301). QA pages are on the list in I:/Engram/apps/engram-dashboard-qa (committed and pushed), answers saved.
- I:/Engram: this session's QA list changes (only the user's check moves a page to done; newest first) are on its origin/master. The repository is 2 ahead and 16 behind with changes of other sessions; the user asked another session to merge it.

## Verification state
- Full CI: 53159672485 for S104, 53194759660 for S105, both passed; after them only documents changed. Re-run = `node scripts/integrate.mjs start`.
- QA in the app passed for both (dark, Windows scale 125 %, development build). Code reviews: full, last verdicts PASS, 단독 family 리뷰 — cross-family 교차검증 없음 (사용자 설정).
- The change of the QA list script: its own test and the real list in headless Chrome; not reviewed.
- **Not verified** (rows in docs/unverified-tests.md): a small window in front keeps its bright title when its page is loaded again, the title after its owner was minimized and restored, "Go to location" brings the window to the front (the PC was locked during QA); graph columns at another Windows scale; "the start works" was shown with a stand-in program, not a real claude.

## Failed approaches (do not)
- Rebuilding a window's focus from focus events: a window a person opens came up dimmed (the blur while it is built counted). The shell asks Windows for the foreground window instead (`light_window.rs` `view_of`).
- Tauri's `is_focused`: false while the WebView holds the keyboard focus.
- Patching single cases of the graph's `fitted`: three review rounds each found another one. The place that makes a fit says what it fitted (`fitIn` in `ReferenceGraphSlot.tsx`), and a changed column width reads no `fitted` at all.
- Headless Chrome from a script on this PC: the exe is under `C:/Program Files (x86)/Google/Chrome/Application/`.

## Resume command
- `git -C I:/Engram/apps/engram-dashboard-wt2 fetch -q; git -C I:/Engram/apps/engram-dashboard-wt2 status -sb | head -1; git -C I:/Engram/apps/engram-dashboard-wt2 log --oneline --first-parent HEAD..origin/master; grep -nE "^\| T-(376|367|395|397|359|372) " I:/Engram/apps/engram-dashboard-wt2/docs/tracking.md | cut -c1-300`

## Decisions
User:
- (묻지 않음) QA 목록에서 페이지를 완료로 옮기는 방법 · 상황: 모든 항목에 답하면 의견이 남아 있어도 자동으로 완료로 넘어감, 여러 프로젝트가 함께 쓰는 스킬 · 선택지 없음 · 고른 것 「고칠방향은 그냥 내가 체크해서 옮기는걸로.」 · 추천과 — · 근거: 「내가 자동이 아니라 내가 옮기는게 맞지 않음?」
- (묻지 않음) QA 목록의 순서 · 상황: 문제가 있는 페이지가 먼저 나오고 그 안에서 최신순이었음 · 선택지 없음 · 고른 것 「html 만들어진 순으로 정렬이 맞는것같은데 완료든 대기든」 · 추천과 —
- S102를 머지할지 · 상황: QA 8개 모두 확인, 노드 크기와 아이콘 의견 둘이 남음 · 선택지 지금 머지 ★ / 의견을 고친 뒤 머지 · 고른 것 「ㅇㅇ 머지해.」 · 추천과 같음 · 근거(Claude): 남은 것은 모양 다듬기라 새 브랜치로 충분함
- 그래프 노드의 너비 · 상황: 모두 190 고정이라 짧은 이름이 절반도 못 채움, 다른 제품은 이름마다 맞춤이 많음(10개 중 6개) · 선택지 이름마다 맞춤 ★ / 열마다 맞춤 / 모두 같은 너비 · 고른 것 「이런식의 형태로 일관되어있으면 열맞춤이 맞는데 애매하긴하네 일단 이걸로 하자.」 → 열마다 · 추천과 갈림 · 근거: 「왜냐하면 이름마다 맞춤은 약간 들쑥날쑥할것같아서.」
- 작은 창 제목 줄의 아이콘 · 상황: 전날 세 창에 모두 넣었음(ADR-0599), 참고했다던 크롬은 확장 프로그램 패널에만 넣음 · 선택지 프리셋과 실행 막힘 창에서는 빼고 그래프는 유지 ★ / 셋 다 유지 / 셋 다 뺌 · 고른 것 「ㅇㅇ 다른건 그대로 하면되는데」 · 추천과 같음 · 근거: 「있어도 되긴하는데 구지 안맞으면 역효과라서」
- 그래프 선이 사라지는 문제를 언제 고칠지 · 상황: S104 이전부터 있던 버그, 배포용 코드에서 100번에 1~2번 · 선택지 별도 작업으로 ★ / S104에 넣음 · 고른 것 「짧든 길든 다음 사이클에 태우면 될듯.」 · 추천과 같음 · 근거(Claude): 이미 master에도 있어 머지를 막을 이유가 없음
- S104를 머지할지 · 상황: QA 답 6개와 CI 통과 · 선택지 머지 ★ / 안 함 · 고른 것 「마스터에 머지는해.」 · 추천과 같음 · 근거(Claude): 남은 문제는 이 변경과 무관함
- (묻지 않음) 공용 툴팁을 누가 할지 · 상황: 약 100곳이 브라우저 기본 툴팁, 규칙이 덜 정해짐 · 선택지 이 세션에서 조사와 시안부터 ★ / 다른 세션에 넘김 · 고른 것 「3번 공용툴팁은 리펙토링한테 다음 작업으로 기억하라고 넘겨.」 · 추천과 갈림
- 시작이 막혔을 때 뜨는 창의 제목 · 상황: 고친 뒤에도 「실행 막힘」으로 남음, 다른 제품은 제목에 문제를 적는 쪽과 안 적는 쪽으로 갈림 · 선택지 처음부터 「프리셋 - 이름」 ★ / 「실행 막힘」 유지 · 고른 것 「ㅇㅇ 그렇게 하던지. 관행에 안벗어나면 그렇게하면 될듯.」 · 추천과 같음 · 근거(Claude): Microsoft 지침과 JetBrains가 제목에 문제를 적지 않음 · 조건: 「관행에 안벗어나면」
- (지적) 「이제 시작 할 수 있습니다? 그냥 빨간색만 없애면 되는거아님?」 → 해결 문구와 [시작] 버튼을 넣자던 추천을 거두고 제목만 바꿈
- (묻지 않음) [위치로 이동] 수정을 남길지 · 상황: 창 하나가 1초 넘게 멈췄을 때만 나는 문제, 늘어난 코드 약 20줄 · 선택지 그대로 ★ / 제거 · 고른 것 「되게 찰나의 차이인데 구현 복잡했으면 제거하고 아니면 이대로 가고」 → 그대로 · 추천과 — · 조건: 「구현 복잡했으면 제거하고」
- S105를 머지할지 · 상황: QA 6개 모두 확인, CI 통과 · 선택지 머지 ★ / 안 함 · 고른 것 「됏음. 머지하면 될듯?」 · 추천과 같음 · 근거(Claude): 탭 줄을 고칠 다른 세션이 기다림
- 읽을 수 없는 프리셋의 줄 · 상황: 눌러도 「읽지 못했습니다」만 나옴, 더블클릭으로 파일에 가는 것이 어디에도 안 적혀 있음 · 선택지 펼치지 않고 「라이브러리에서 보기」 표시 ★ / 지금 그대로 · 고른 것 「제안이 맞아보이긴하는데 그냥 모왔다 한꺼번에 수정해야될듯.」 · 추천과 같음 · 근거(Claude): JetBrains와 OBS가 줄에 쓸 수 있는 동작을 보여 줌 · 조건: 「모왔다 한꺼번에 수정」
- (묻지 않음) 노드 너비의 한도 240 · 상황: Claude가 정한 값, 숫자 하나라 바꾸기 쉬움 · 선택지 240 ★ / 다른 값 · 고른 것 「240 수치라는게 적절한지는 나중에 체크는 해보겠지만 어쨋든 ok」 · 추천과 같음 · 근거(Claude): Dify 240, GitLab 240~384

Claude (told to the user, not objected to):
- ADR-0609 (limits 96 and 240), ADR-0610, ADR-0611. A renamed agent or another language can lay the graph out again; a view the user moved stays.
- With a graph search that matches nothing, an update that adds a node keeps the view instead of fitting the whole graph.
- The preset symbol stays (stacked sheets); sliders would collide with our settings symbol.

Open, none urgent, waiting for the user:
1. T-389 (1): claude's window title switched off = letters wait until the agent used an Engram tool once. Keep, or write at once.
2. T-289: start the agents again after the daemon was restarted (recommended in the item: reopen what ran, a switch that is on).
3. Helper programs of the QA (csc.exe): the user reworks the QA skill in skill-factory.
4. T-349 and T-392 wait for the rework of the phone's screens.

## Left on this PC
- Do not delete anything else under I:/engram-qa or I:/demo, nor Claude's session records, until the user says so (they allowed only S104's QA folder, which is gone). E:/demo-trust (empty) was left to the user.
- `.claude/handoff/attachments/s104-vanishing-lines` and `s105-qa-kit`: scripts that drive the graph and the small windows in the app, useful for a QA of the same places. Not committed.

## Stop conditions
- Nothing of the batch starts before the user says so. Every merge into master needs the user's yes.

## Reference paths
- docs/tracking.md (the six rows above) · docs/process/S105-graph-and-window-bugs/README.md · docs/decisions/0609, 0610, 0611 · docs/conventions/ui-rules.md R46, R60

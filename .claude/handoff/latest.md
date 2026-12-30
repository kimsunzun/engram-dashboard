# S98 and S101 are in master; next: S102, "Presets…" and the reference graph in light windows of their own (looks and places decided, the TRD is next)

## What to know first
- **S98 (a start without its working folder is refused, R50) and S101 (T-28, a letter waits for a starting claude) are merged.** Nothing of them is open except what "Open" lists.
- **The user is going through the test result page** (docs/process/S101-letter-before-ready/test-result.html, also on their "QA 목록"; it holds S98's ten items too). If they paste answers (「테스트 결과: …」), items with 「문제 있음」 or 「수정」 are a QA failure to fix. Talked through so far: 1, 4, 7, 9 to 12, 14; no fault found in the two topics.
- **Do not delete anything under I:/engram-qa, I:/demo or Claude's session records until the user says so.** QA workers must not compile and run helper programs of their own (no csc.exe) until the user has decided; .claude/skill-bindings/qa-verify.md (about line 169) still tells them to. Write "CDP and DOM only" into every QA brief.
- Say things to the user in plain short sentences with what is seen on the screen. Item titles such as "시작이 아닌 동작" or "손가락으로 쓰는 화면" had to be explained one by one.
- The repository is public: no real names, accounts or home paths in pages and pictures.
- A release app (PID 21724) and its daemon (7004) from this worktree's target/release are the user's: do not touch them or build a release over them.
- PC limits: one heavy run at a time, --test-threads=4, VITEST_MAX_WORKERS=4; the daemon tests need CI's six --skip names, else a real claude starts. claude showed 89% of the weekly limit on the morning of 2026-12-30.

## One-line status · next first action
- Status: S102 has its decisions, mocks, guidance draft and code map on the branch; no code is written. No worker runs, no app of ours runs.
- **Next: write docs/process/S102-light-windows/trd.md** (format = .claude/skill-bindings/implement.md), from README.md, code-map.md and window-rules-draft.md in that folder. Then design review (full), ADR, coding, review, QA with a test result page.
  - Look first whether origin/v0.5.0/fix/pc-connection-page (S100) is in master: it changes the same shell files and brings placement with work areas (WindowHost::place_over, on_a_monitor, state/landing.rs). If it is not merged, tell the user and build on master so that it can be taken in later.
  - The TRD must answer: the graph view without a slot (its requests go by slot id today), graph slots made by hand, what the LLM commands answer (new command generation, prompts/engram-help.md), keys in the graph window, edits still waiting when a preset window closes, the phone (no OS windows; precedent src/device/BlockedLaunchDialog.tsx).
  - The guidance goes into docs/conventions/ui-rules.md with the code, as a default that may be departed from, not as an order; the proposed convention rows (C64 to C66) are in the research report's topic, take fresh numbers.
- After it: T-391, one shared tooltip for the app, on the same placement; its touch part waits for the phone's screens.

## Repo state (measured 20261230-141002; the handoff commit follows)
- I:/Engram/apps/engram-dashboard-wt2, branch v0.5.0/feat/light-windows at 542ca4114, level with its origin, 8 ahead of and 0 behind origin/master (71021d9bf). No tracked changes; 167 untracked entries, old, of several sessions.
- The 8 commits are docs only (S102, tracking T-391, one line in ADR-0583).
- Numbers used last: S102, ADR-0590, T-391, R52, C63. Take new ones from all refs.

## Verification state
- S98: full CI 52572956116, QA PASS. S101: full CI 52661652503 on the merged tree, QA PASS (claude 2.1.354 and codex 0.180.0 lanes passed; the app with a real claude, the trust question included). Re-run = .claude/skill-bindings/qa.md.
- S102: nothing to run yet. The mocks were rendered and looked at.
- **Not verified:** a real phone; a network folder that does not answer; light and e-ink themes for R50; claude with its window title switched off (known limit, T-389); from S102's scout, read in code and not tried: the launch-blocked window is placed without leaving out the taskbar, and "hide all windows" may leave it on the screen.

## Failed approaches (do not)
- mutate.mjs in wt2: "marker scan before mutation: found" (old records under .claude/handoff). Use a detached copy of the commit, without the untracked files.
- CDP Emulation.setEmulatedMedia with pointer: coarse does nothing in this WebView; Emulation.setTouchEmulationEnabled works.
- `engram mail send` from a claude agent: refused (MAIL_NOT_ALLOWED); claude and codex send with eg_send (MCP). The QA binding does not say so; it cost three model turns.
- Holding codex's letters until its first idle report: its sandbox setup screen reports idle too, and versions before 0.163 report nothing (ADR-0590).
- A script that waits for the result of one still running: after 30 s they run side by side. Put both into one script.

## Resume command
- `git -C I:/Engram/apps/engram-dashboard-wt2 fetch -q; git -C I:/Engram/apps/engram-dashboard-wt2 log --oneline -10; git -C I:/Engram/apps/engram-dashboard-wt2 log --oneline --first-parent HEAD..origin/master; git -C I:/Engram/apps/engram-dashboard-wt2 merge-base --is-ancestor origin/v0.5.0/fix/pc-connection-page origin/master && echo S100-merged`

## Decisions
User:
- S98을 master에 머지할지 · 상황: 전체 CI와 앱 확인이 끝났고 사용자는 결과 페이지를 아직 안 봄 · 선택지 머지 ★ / 안 함 · 고른 것 「쭉쭉 진행해 QA는 이따가 확인할게.」 · 추천과 같음
- (묻지 않음) 두 작업의 QA를 보는 방법 · 상황: 자러 가면서 남긴 말, S98 결과 페이지는 이미 있고 T-28은 진행 중 · 선택지 없음 · 고른 것 「잘테니깐 이따가 qa 결합시키던가」, 「작업들 다 하고.」 · 추천과 —
- S101(T-28)을 master에 머지할지 · 상황: 전체 CI와 앱 확인 통과 · 선택지 머지 ★ / 안 함 · 고른 것 「머지는 그냥 너가 알아서 하면 되는데.」 · 추천과 같음
- codex가 시작 질문을 띄운 동안 메일을 붙잡아 둘지 · 상황: 전부터 있던 드문 문제, 메일의 Enter가 폴더 신뢰나 업데이트에 답할 수 있음 · 선택지 고침 ★ / 나중에 · 고른 것 「일단 나중에.」 · 추천과 갈림
- (묻지 않음) 메뉴에서 여는 그래프와 프리셋을 어디에 띄울지 · 상황: 빈 슬롯에 넣고 없으면 거절하던 동작, 그래프 거절은 Claude가 정한 것(ADR-0503, 2026-12-12) · 선택지 없음 · 고른 것 「참조 그래프나 그런것들은 보통 팝업으로 따로 띄워야지. 당연한거 아냐?」, 「구지 탭있는 전체 버전이 아니라 그냥 닫기만 있는 경량툴팁으로 띄우면 되는거잖아.」 · 추천과 — · 근거: 「보통 뭐 하면서 나오는게 슬롯에 붙는다는것 자체가 애매한것같은데?」
- 새 창의 모양 · 상황: 시안 세 가지를 그려 보임, 아직 만들지 않음 · 선택지 얇은 제목 줄이 있는 창 ★ / 막혔을 때 뜨는 창과 같은 모양 / 다른 곳을 누르면 닫히는 팝업 · 고른 것 「얇은 제목 줄이 있는 창이 맞아보이고 이거 공용화 해야될것같은데?」, 「제목줄이 있는 큰 창은 추천이 맞아보이고.」 · 추천과 같음 · 근거(Claude): 옮길 수 있고, 라이브러리에서 고르는 동안 닫히지 않음
- 프리셋 창에서 그래프를 눌렀을 때의 자리 · 상황: 겹치지 않게 하는 전용 규칙을 제안함 · 선택지 프리셋 창 옆 ★ / 전용 규칙 없음 · 고른 것 「일단 그래프 눌렀을 때 저렇게 까지 해야되나 싶은데」, 「일단 프리셋창은 그냥 덮여도 됨.」 · 추천과 갈림
- 작은 창과 그래프 창이 뜨는 위치 · 상황: 트리만 좁게 따로 띄워 쓰는 일이 많음 · 선택지 누른 창이 그래프보다 좁으면 옆, 아니면 가운데 ★ / 옆, 자리 없으면 반대쪽, 다 안 되면 가운데 · 고른 것 「옆에 띄우고 자리 없으면 반대쪽으로 넘기는? 그런룰이라는거지? 다 안되면 그냥 가운데?」 · 추천과 갈림
- (지적) 「음? UI 규칙은 반드시 그렇게하라 그러는건 아니고 나중에 똑같이 복사해서 만들지 말고 최대한 공용화 ㅏ하라는거임.」 → 창 규칙 초안을 의무 목록에서 "복사하지 말고 공용을 쓴다"가 먼저 오는 안내로 바꿈
- 앱 툴팁을 공용 부품 하나로 만들지 · 상황: 100곳쯤이 브라우저 기본 툴팁, 두 곳은 앱이 직접 그림 · 선택지 할 일로 올림 ★ / 안 함 · 고른 것 「내말은 저 기능을 공용으로 쓰자는거지.」 · 추천과 같음 · 근거(Claude): 모양과 뜨는 시간을 정할 수 있고 두 종류가 섞이지 않음
- (묻지 않음) 터치 화면에서 막힌 이유를 보이는 방법 · 상황: 지금은 줄 끝에 글자로 보여 이름과 이유가 함께 잘림, 폰 화면은 아직 다듬기 전 · 선택지 없음 · 고른 것 「음? 아이콘 터치할때 툴팁 나오면 되잖아.」 · 추천과 — · 조건: 「근데 터치 관련된건 나중에 얘기하는게 좋을텐데 아직 제대로 작업 안됨.」
- 막혔던 채팅 에이전트가 정상으로 켜졌다 꺼진 뒤 ⊘를 다시 띄울지 · 상황: 성공이 실패 기록을 지우지 않는다는 2026-09-15 결정(ADR-0202)의 예외, 지금 방식으로 이미 만들어 둠 · 선택지 안 띄움 ★ / 다시 띄움 · 고른 것 「ㅇㅇ」 · 추천과 같음 · 근거(Claude): 한 번 정상으로 켜졌으니 예전 표시를 남길 이유가 없음
- (묻지 않음) 핸드오프 시점 · 상황: 새 창 만들기는 다음 세션으로 넘기기로 함 · 선택지 없음 · 고른 것 「일단 얘기 다하고 QA쪽 얘기까지 다 끝나고 핸드오프하자.」 · 추천과 —

Claude:
- R50: with a finger the words stay at the row's end (no tooltip there); the reason of a refusal stays in the tooltip while ⊘ stands, also after other actions.
- ADR-0590 (fact `starting`, two evidences, no clock, the write bound to the incarnation, codex left out). Grounds and rejected alternatives stand there.
- S102 defaults, told to the user and not objected to: one preset window per agent, one graph window, opened again = brought to the front where it stands; Esc closes, a press elsewhere does not; the place is not remembered; no detail card in the preset window (a double click goes to the item in the library); the launch-blocked window gets the same title row; a window belongs to the tab window it was asked from and closes with it; the menu opens the graph window even if a graph stands in a slot.

Open (ask one at a time, none is urgent):
1. T-389 (1): claude's window title switched off = letters wait until the agent used an Engram tool once. Keep (as built) or write at once when the variable is set.
2. The helper programs of the QA: drop window measuring that CDP cannot do ★, or keep one tool in the repository with its source and hash. Then correct qa-verify.md. The user is reworking the QA skill in skill-factory, so it may be settled there.
3. T-289, T-349, T-367 with T-374 (3) and (4): as before, waiting by the user's word. T-389 (2), codex: later.

## Left on this PC
- E:/demo-trust (empty; deleting it was refused, the user was given `! rmdir E:/demo-trust`), two trust entries for it in claude's state. I:/demo/projA, projB, home. Sessions of claude and codex from the lanes.
- .claude/handoff/attachments/t28-claude-ready (untracked), with the recordings of 2026-12-30.

## Stop conditions
- S100 not in master when coding of S102 starts: say so before touching popout.rs, placement.rs, ports.rs.
- A merge of S102 into master needs the user's yes.

## Reference paths
- docs/process/S102-light-windows/ (README.md, code-map.md, window-rules-draft.md, mocks.html, mocks-tree-window.html) · docs/research/light-tool-windows-2026-12-30.md · docs/tracking.md rows T-386, T-389, T-391

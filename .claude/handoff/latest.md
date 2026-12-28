# Handoff: S79 is on master; S92 (stopping an agent asks while it works) is started, then popups that leave the window

## Know first
- The user said the pile is too big (「지금 쌓인게 너무 많다」) and wanted the work done in one go after a handoff. Do not widen the scope; start S92 when they say go.
- They answer questions one at a time. Compare with agent apps first, never with an unknown one; name what happens on screen; short answers.
- Main was corrected several times for comparing the wrong thing. "Stop" in other apps ends a turn (our Esc); our "Stop agent" ends the process.
- The PC link ("Connect with other PCs") is never turned on on this PC (company network). A session at home checks it on two PCs with master 33ac175cb: connect, one mail each way, daemon off and on.
- Only one agent that builds or runs full tests at a time (new rule in global-rules).

## One-line status · next first action
S79 merged as c5a142ee4. S92: colours and wording are committed, review and QA pending. Next: write docs/process/S92-stop-asks/trd.md (the working signal), have it reviewed, show the user the short version, build.

## Work left, in order
1. **S92, the question before Stop.**
   - Chat: ask only while a turn runs. The daemon knows it (`TurnObservations` in crates/engram-dashboard-agent/src/turn.rs); `AgentInfo` carries no turn state, so the tree cannot see it yet. Work left in the background after a turn has no signal.
   - Terminal: Codex reports by OSC 7501 and it passes our ConPTY as it is. Claude's probe reply is discarded by Windows' ConPTY; ways: Claude hooks (http, per-agent --settings) or an early re-encoded reply. Main leans to hooks for Claude and OSC 7501 for Codex (not decided, not measured with the real daemon). Unknown state = do not ask (main's default). Esc and a permission wait were not confirmed live. ADR-0245 forbids sending Ctrl+C or Esc to a terminal; ADR-0216 removed an earlier hook route, read why first.
   - Text proposed to the user: 「builder」 에이전트를 종료할까요? / 하던 작업과 실행 중인 명령이 중단됩니다. / ☐ 다시 묻지 않기 [취소] [종료]; the confirm button is not red (ui-rules R34). ui-rules R42 still says that stopping does not ask: change it with the code.
   - Review the two commits already there (43b3a187b, 37d7d72ad) together with it, then /engram-qa, full CI, and ask before the master merge.
2. **Popups that leave the app window (T-365)** - a topic of its own: research, TRD, then the usage popup first, the menus next; dialogs stay inside. Closed by a press outside (another program too), Esc, its opener, the app window moving. Check branch v0.5.0/refactor/popup-behaviour (wt6, S90) first: it has commits after its merge.
3. Later, with the user: the launch-blocked window (T-367), light and e-ink (T-337), themes per area (T-366), the monitoring picker's rework (T-330: look at other apps first, bring proposals), cancelling a chat turn before the kill (T-364), Shift+F10 opening another row's menu (T-344).

## Repo state (measured 2026-12-28 23:48)
- I:/Engram/apps/engram-dashboard is on v0.5.0/feat/stop-asks at 1e3297059, 4 commits ahead of origin/master bf2274917, 0 behind, pushed; this handoff's commit comes on top. Tracked files clean; untracked .claude/explain/ as before.
- Can be deleted: I:/engram-qa/engram-qa-20261227-034223, and the worktree I:/engram-qa/wt-before once nothing uses it (a vite on 1431 did on 2026-12-27).
- Tracking numbers T-364 - T-367 were taken from the newest 14 branches only: check for collisions at the merge.

## Verification state
- S92 so far: tsc 0; vitest of src/components/agent, src/commands, src/slots/settings, src/slots/library, src/components/ui, src/styles, src/i18n green (one pinned test corrected afterwards, its file 17 of 17). **Not run: the whole suite, cargo test of the shell (it reads the i18n files), the gates block, review, QA, the app.**
- S79 at the merge: full CI run 52217173304 passed; the QA (PARTIAL: five tests that prompt a real claude not run) was on 1dbec0049, before S87 was merged in. No cross-family review (user setting).
- Re-run: `npx tsc --noEmit`; `node scripts/affected-tests.mjs` and its lines; /engram-qa.

## Failed approaches
- A tree snapshot with GIT_INDEX_FILE exported before `git rev-parse --git-path index` returns the new path and gives a broken tree: read the index path first. A path list for the snapshot must include prompts/.
- The page capture tool (made-up data in headless Edge) and its shots were in a session scratch folder and are gone; the pictures are in docs/process/S79-chrome-ui/final-report/. It has to be built again for new pictures.
- `$` with .cwd() on a command that itself does `cd` moved the shell's working directory; use one helper with a fixed cwd.

## Decisions
User decided:
- "다른 PC와 연결"을 켤 때 "같은 네트워크"도 켤지 · 상황: 규칙 R31은 항상, 만든 것은 켜진 방법이 없을 때만, 바꾸기 쉬움 · 선택지 없을 때만 ★ / 항상 · 고른 것 「ㅇㅇ 그렇게 하고 다음 꺼 물어봐.」(항상 켜는 것으로 줄인 규칙에) · 추천과 갈림 · 근거: 「같은 네트워크 켜도 상관없을듯」
- 에이전트 삭제 때 확인 창을 띄울지 · 상황: 누르면 바로 삭제, 되살리는 기능 없음 · 선택지 확인 창 ★ / 안 함 · 고른 것 「ㅇㅇ 확인창 넣어야될듯.」 · 추천과 같음 · 근거: 「이거 삭제하면 다시는 못찾으니깐」
- (묻지 않음) 화면 개편을 master에 머지 · 상황: 결정 5개가 남음, 모두 나중에 바꾸기 쉬움 · 선택지 머지 ★ / 안 함 · 고른 것 「일단 머지하고 나중에 수정해도 되는거잖아. 진행해.」 · 추천과 같음
- (묻지 않음) "Stop agent"의 빨간색 · 상황: 골랐던 그림(2026-12-27)에는 종료가 빨강, 다시 켤 수 있는 동작 · 선택지 빨강 / 보통 색 · 고른 것 「저 Stop agent는 빨간색으로 할 정도까지는 아닌 느낌」 · 추천과 —
- (묻지 않음) 빨간색을 쓰는 범위 · 상황: 새 ID 키 만들기 버튼이 빨강이라 이질감이 있다고 함, Chrome 초기화 줄은 빨강 아님 · 선택지 여는 버튼은 보통 색 ★ / 그대로 · 고른 것 「삭제 제거? 그것만 빨간색으로 하면 되는데」 · 추천과 같음
- 에이전트를 종료할 때 물을지 · 상황: 프로세스를 바로 강제 종료, 서브에이전트도 끊김, 채팅은 작업 중인지 데몬이 앎, 터미널은 모름 · 선택지 일하는 중일 때만 ★ / 항상 / 안 함 · 고른 것 「일단 채팅은 하면 되는데 터미널은 음.. 다른데는 어떻게 했는지보고 처리해.」 · 추천과 같음 · 근거: 「실제 작업중일때만 물어봐야되는거잖아」 · 조건: 「정 뭐하면 버튼을 빼도 되고.」
- (지적) 「야 좀 다르잖아. 우리 멈추기는 esc 잖아.」 → 다른 앱의 Stop(턴 중지)과 비교한 결론을 버리고 프로세스를 끄는 경우만 다시 비교함
- (지적) 「음? 너 에이전트 있는 것하고 비교해야지 왠 vscode」 → 에이전트 앱 6개의 삭제 확인을 근거로 다시 냄
- 삭제 확인 창의 한국어 문구 · 상황: 주어 없는 "되돌릴 수 없습니다."가 어색하다고 함 · 선택지 "이 작업은 되돌릴 수 없습니다" ★ / 그대로 · 고른 것 「이 작업은 되돌릴수 없습니다? 도 나쁘지않은데 다른것도 한번 참고해봐.」 · 추천과 같음
- (묻지 않음) 창 밖으로 나가는 공용 팝업 · 상황: 작은 창에서 사용량 팝업이 일부만 보임, 배치와 닫기 규칙은 이미 공용 · 선택지 공용 부품에 별도 창 띄우기 / 사용량 팝업만 ★ · 고른 것 「공용 팝업 시스템 하나 만들라고.」 · 추천과 갈림 · 근거: 「창이 작으면 보이지 않잖아」 · 조건: 「포커스된 UI 밖에 클릭하면 닫아버리면 되려나?」
- 사용량 팝업의 배치 · 상황: 전에 고른 표, VS Code식은 높이가 두 배쯤 · 선택지 지금 표 ★ / VS Code식 블록 · 고른 것 「사용량 팝업은 지금이 좋긴한데」 · 추천과 같음
- 팝업 뒤 어둡기 · 상황: 지금 50%, VS Code도 50% · 선택지 50% ★ / 더 밝게 · 고른 것 「덜 어둡게 하면 되니깐 code 스타일로 따르면 될듯.」 · 추천과 같음
- 라이트와 e-ink 테마 색 · 상황: 만들어진 상태, e-ink 탭 아래 줄이 굵어 보임 · 선택지 지금 정함 / 나중에 · 고른 것 「그냥 두고 다음에 얘기하면 될것같은데」 · 추천과 —
- 실행 막힘 창 · 상황: 깨진 프리셋을 누르면 선택되고 펼쳐지지만 볼 것이 없음, 더블클릭하면 라이브러리로 감 · 선택지 그대로 ★ / 짧은 알림창 · 고른 것 「이건 좀 봐야될것같은데 그대로 두고 핸드오프 하자.」 · 추천과 같음
Claude decided: "Stop agent" keeps its place in the slot menu (no red, so no reason to move it) · [Discard All] lost its red too (it opens a question) · terminal agents without a known state are not asked about (default, open for the TRD) · S79's report stays as it is, its open list is out of date.
Open: how Claude's working state is read (hooks or OSC 7501) · T-367 · T-337.

## Stop conditions
A master merge · turning the PC link on here · a screen change with no outside basis · shipping conpty.dll with the app (a new dependency: ask first).

## Reference paths
- docs/process/S92-stop-asks/README.md · docs/research/stop-confirmation-and-working-signal-2026-12-28.md · docs/research/osc-7501-through-conpty-2026-12-28.md
- docs/conventions/ui-rules.md R34, R42 · docs/tracking.md T-330, T-337, T-344, T-364 - T-367 · docs/decisions/0546, 0547, 0548, 0550, 0566 (popup closing)
- Report for the user: docs/process/S79-chrome-ui/final-report.html

## Resume command
`git status -sb | head -3; git log --oneline -6; cat docs/process/S92-stop-asks/README.md`

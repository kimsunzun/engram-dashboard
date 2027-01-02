# Handoff: S100 is pushed and waits for the merge; the next bundle is decided but for two questions

## Know first
- **Not merged.** The user has neither said yes nor no; they were going through the QA page (14 of 22 answered when last seen) and have not pasted the answers. Item 17 is "문제 있음" by their words (the rows of the connection methods, see the bundle). Ask once, in one sentence: merge now and do the rest on a new branch (recommended: nothing of the bundle needs to be in first), or put the bundle in first.
- **This session ended on a full context at the user's word** (「그냥 핸드오프 하는게 좋겠다」).
- **Never have a worker look at remote-access products' sites on this PC** (AnyDesk, TeamViewer, Parsec, RustDesk). Main put them into a research list today: AnyDesk and TeamViewer were refused by the security check, requests to parsec and rustdesk.com went out (403, no answer); nothing was downloaded. The user: 「야 저번에 막지 않았나?」. They were told that the security team may ask.
- **The user's standing complaint of this session: look at what other products do BEFORE building or proposing, and build it once, shared.** Grey pages, hidden stacked texts and 20 failure sentences were Claude's own ideas and had to be undone. The shared parts are listed in the table of docs/conventions/README.md.
- Short, plain answers to what was asked; when they say 「뭔소리야」, show a small picture of the real screen (capture harness) or an UMG comparison. They are an UE UI programmer.
- Company PC: never turn on "Connect with other PCs" or "Allow phones to connect".
- No running commentary: they want to be told when a thing is done.

## One-line status · next first action
S100 third round: built, reviewed, QA run, full CI passed, pushed, on the QA list. Next: ask whether to merge; on a yes: `node scripts/integrate.mjs merge v0.5.0/fix/pc-connection-feedback --run 53171737752 --message docs/process/S100-pc-connection-page/merge-message.txt` (only documents came after the tested commit 2496f2c83; if master has moved with code: merge origin/master in, push, `integrate.mjs start`, wait, merge with the new run id).
Then the next bundle, one branch, nothing started. The user wants it done in one go (「몰아서 작업함」):
1. T-409 (decided): take out the question about a PC list changed outside Engram; reverses ADR-0389 decision 6 and ADR-0585. Research Syncthing's source and KDE Connect first (repositories only), then a short TRD.
2. T-410 (decided): one place for a failure in the shared dialog, right above its buttons; the shared sentence by itself, other words only when passed.
3. **Question 1, asked and not answered:** the rows of the connection methods. Proposed: one line of text, [Edit...] beside the switch, the field and the rest of the text in a dialog; a value of one's own shows in the row. Picture = docs/process/S100-pc-connection-page/method-rows-edit-button.png. Basis (survey of 2027-01-02): a button, dialog or page of its own = Windows 11 (proxy, hotspot), Android (private DNS), iOS, macOS sharing; always shown, grey when unused = Edge, JetBrains, PowerToys, Syncthing; only when needed = Chrome. No product found with switch and button in one row. Texts proposed: relay 「다른 네트워크에 있는 PC나 휴대폰과 연결할 때 필요합니다.」, direct 「서버를 거치지 않고 바로 연결합니다. 공유기에 포트 포워딩(UDP)을 설정해야 합니다.」, lookup 「두 PC의 릴레이 서버가 다를 때만 양쪽에서 켜세요. 켜면 ID와 릴레이 주소가 서버에 등록됩니다.」. It would replace ADR-0606 decision 3 and R47. The label "Chrome's way" on method-rows-text-above-or-below.png is wrong: Chrome shows its field for "Custom" only; C89 says it right only in part, correct it.
4. **Question 2, asked and not answered:** an elapsed time without seconds: 「방금 → 1분 전 → 2분 전」 (「올라가는 초인데」, 「0초는 뭔가 버그같아보이는데」). The chat's wait keeps its seconds. Changes ADR-0608 decision 3 and R64. Basis: Android's DateUtils default is minutes ("0 minutes ago"); VS Code "지금" under 30 s; Korean files: 「방금 사용」, 「방금 생성됨」 (Chrome), 「방금 수정함」 (Signal), 「방금」 (Mattermost, Discourse); 「지금」 alone (VS Code, Android's short form, Signal).
5. **Not yet shown to the user:** the words of "last connected". Survey in Korean: label then time is the usual form for devices: Chrome Remote Desktop 「최근 온라인 접속일: …」 (file opened by main), Telegram 「마지막 접속: 」 (opened by main), Jellyfin 「마지막 활동 …」, Syncthing 「최근 연결」; time then verb: Chrome 「N일 전 사용됨」, Instagram 「15분 전 활동」; nobody found with 「연결 끊김 · 30초 전」 or 「N분 전에 끊김」. Recommendation: 「연결 끊김 · 마지막 접속 3분 전」, English "Last seen 3 minutes ago" (Teams, Telegram, Home Assistant, Syncthing).
After the bundle: T-385, chat with an agent of another PC (research, then the PRD with the user, one question at a time); smaller: T-219, T-391, T-399, T-404, T-408.

## Repo state (measured 2027-01-02 09:05; this handoff's commit follows)
- I:/Engram/apps/engram-dashboard, v0.5.0/fix/pc-connection-feedback, HEAD a3f5d09ff, pushed; origin/master is in it (0 behind). One new picture goes in with this handoff.
- I:/Engram/apps/engram-dashboard-qa: clean and pushed; the page is on the list.
- I:/Engram: 16 behind origin, 0 ahead; uncommitted there: settings.json and two hook files of another session, not ours.

## Verification state
- Full CI 53171737752 on 2496f2c83: passed. After it documents only.
- QA on 2496f2c83: **PARTIAL**. Everything run passed (5,100 tests run by QA, mutation caught, live scenes in the real app); one step was simulated because the desktop was locked: another window gets the focus while a kept name stands in the field (row in docs/unverified-tests.md).
- Reviews: three pieces light, whole task full with a checker, the fixes after QA full; last verdict PASS. 단독 family 리뷰 — cross-family 교차검증 없음 (사용자 설정).
- Not run: a real link or phone, [Reconnect], light and e-ink, a real agent's launch notice, a real chat wait.
- Re-run: `npx tsc --noEmit` · `npx vitest run src/slots/settings src/components/ui src/components/launch src/lib` · the state of CI: `node scripts/integrate.mjs status 53171737752`.

## Failed approaches (do not)
- Hidden stacked texts to keep a row's height; a grey page for a lost daemon; a sentence for each command: all undone on the user's word.
- Sending a kept value again on every blur: × of the popup, a dialog that opens by itself, a tab switch and another window all blur the field, and the popup came back for ever. `isLeft` in settingControls.tsx holds the cases.
- Counting NOT_FOUND to an Ignore as done: the daemon says the same for a request that was pushed out.
- Pressing [Reconnect] in an app under test: its daemon takes the real data folder.

## Resume command
`cd I:/Engram/apps/engram-dashboard && git fetch -q && git status -sb | head -2 && git log --oneline -3 && git log --oneline HEAD..origin/master | head && node scripts/integrate.mjs status 53171737752`

## Decisions
User:
- 글자가 한 줄에서 두 줄로 늘 때 아래가 밀려도 되는지 · 상황: 2026-12-30에 「텍스트가 한줄에서 두줄됐는데 스크롤이 바뀌는건 이상하잖아」로 정하고 만든 뒤, 그렇게 하는 설정 화면을 찾지 못함 · 선택지 밀림 ★ / 자리를 비워 둠 · 고른 것 「그냥 두면 두는걸로 하고.」 · 추천과 같음 · 근거: 「스크롤바 움직이는것도 관행이라면 따로 처리 안해도 될듯.」
- (지적) 「야 니 처리할때 관행보고 처리하라고 했잖아. 저 회색 내가 지시한것도 아니었잖아.」 → 데몬이 끊겼을 때의 회색 처리를 빼고 창 위쪽 알림에 맡김
- (묻지 않음) 시간 표시를 함수 하나로 묶을지 · 상황: 「몇 분 전」을 두 화면이 다른 문구로 따로 만들고 있었음 · 선택지 묶음 ★ / 안 함 · 고른 것 「함수화 시키고 타입에 따라 온오프 공용화 하고.」 · 추천과 같음 · 근거: 「구글애들거로 벤치마킹으로 하면될듯.」 · 조건: 「타이머를 가진 UUserWidget 이 적절해.」
- 1분이 안 됐을 때의 표시 · 상황: 제품마다 다름, 사용량 화면은 「방금」이었음 · 선택지 방금 ★ / 1초 전, 2초 전 · 고른 것 「방금은 하지말고 말한대로 시간 명확하게 표시하는게 좋고.」 · 추천과 갈림
- (묻지 않음) 실패 문구를 어디에 띄울지 · 상황: PC 연결 화면에만 문구 20개가 누른 자리마다 나옴 · 선택지 공용 팝업 ★ / 누른 자리 · 고른 것 「그 오류문구 공용처리를하려면 팝업으로 처리해야되는데」 · 추천과 같음 · 근거: 「만약에 해당 UI 근처에 하려면 다 케이스 바이 케이스가 되잖아.」
- (지적) 「다른 곳도 그렇게 한데? 하나하나 문구 하지는 않았을것같은데」 → 실패 문구를 앱 전체에서 두 개로 줄임
- (묻지 않음) 팝업 규칙의 기준 · 상황: 실행 알림이 이미 VS Code의 시간을 따르고 있었음 · 선택지 없음 · 고른 것 「팝업은 왠만하면 마소나 구글 따라서 업데이트해.」 · 추천과 — · 조건: 「갈리는건 나한테 물어보던가」
- (지적) 「이상한데. 입력이 메인이어야되는데 설명이 메인같잖아. 다른사례 들어서 적절한거 찾아봐. 안되면 그냥 설명 밑이나 위에 다 적던지」 → 이름과 설명을 왼쪽에 두는 안을 거두고 설명은 모두 위, 입력칸은 아래로 만듦
- (지적) 「이게 코더가 알아야되나 메인세션이 알아야되나. 코딩 규약 느낌에 가까울것같은데」 → 공용 부품을 먼저 찾으라는 줄을 CLAUDE.md 대신 코딩 규약에 넣는 안으로 바꿈
- 공용 부품을 먼저 찾으라는 한 줄을 코딩 규약에 넣을지 · 상황: 원칙은 공용 규약에 이미 있고 어디를 찾을지만 없음 · 선택지 이 세션이 넣음 ★ / 안 함 · 고른 것 「그냥 팩토리에게 일 넘겨.」 · 추천과 갈림 · 근거: 「이럴수록 공용으로 누적하는게 중요함」
- PC 목록 파일이 밖에서 바뀌었는지 묻는 기능을 뺄지 · 상황: Claude가 설계 때 넣은 기능, 관련 파일 약 28개, 빼면 파일을 고쳐 PC를 끼워 넣어도 알아채지 못함 · 선택지 뺌 ★ / 둠 · 고른 것 「빼 저거 구지 필요엇어보임.」 · 추천과 같음 · 근거: 「지금처럼 뭔가 주렁주렁 따라올거삭ㅌ아서. 그리고 구현도 복잡한거 아냐?」 · 조건: 「작업은 핸드오프 이후에 얘기하면 될듯. 몰아서 작업함.」

- 공용 대화상자에 실패 문구 자리를 하나 둘지 · 상황: 대화상자마다 한 줄씩 붙이고 있고 13개에 있음, JetBrains와 Eclipse와 IBM Carbon은 공용 대화상자에 자리가 있음 · 선택지 공용 자리 하나 ★ / 팝업을 대화상자 위로 · 고른 것 「ㅇㅇ 그래 자리 하나서 해.」 · 추천과 같음 · 근거: 「다른문구도 오게하면 되는거잖아.」
- (지적) 「연결끊김. 마지막 연결 30초 전 -> 이 문구가 이해됨?」 → 「마지막 연결」 문구를 바꾸기로 하고 다른 앱의 한국어 문구를 조사함
- (지적) 「저런 상황이 많은데 너가 그런케이스를 못찾았다는건 그냥 찾기 싫다는거 아님?」 → 번역 파일 몇 개 대신 기기 앱과 메신저까지 넓혀 다시 조사함
- (지적) 「0초는 뭔가 버그같아보이는데..」 → 구글 기본값대로 0부터 세는 안을 거두고 초를 빼는 안을 냄
- (지적) 「아무리 봐도 어색한데 뭔가 글이 많고 입력은 밑에있고」 → 설명을 모두 위에 두는 모양을 거두고 글 한 줄에 [편집…] 버튼을 두는 안을 냄

Claude (told to the user, no objection):
- ADR-0606, 0607, 0608; 64 and 48 px as Chrome's rows; popup values of VS Code, and the same words once (ours); in an open dialog a failure stays in the dialog; to remove what is gone is no failure, to ignore it is one; a kept value goes again on Enter or on leaving the field, never by itself.
- T-385 before the small ones after the merge; T-409 to be settled with it.
Open: the merge · questions 1 and 2 above · the words of "last connected".

## With the skill factory (session in I:/Engram/agents/skill-factory, message sent, not known to be read)
- One line in .claude/skill-bindings/code-conventions.md: where the shared parts are, and to report a new one. 
- Review and implement bindings: a screen change without a product it follows is a finding (feedback row of 2027-01-01, engram-review/feedback.md).
This session does not touch these files.

## Stop conditions
- Merging without the user's yes · turning the link switches on · code of T-409 or T-385 before the talk.

## Reference paths
- docs/tracking.md T-385, T-408, T-409, T-410 · docs/decisions/0606, 0607, 0608, and for T-409 0389, 0585, 0586, 0549 · docs/process/S100-pc-connection-page/README.md, merge-message.txt · docs/conventions/README.md

## Clean-up command for the user (Git Bash), still open from the session before
`rm -rf -- 'I:/Engram/apps/engram-dashboard/target/qa' 'C:/Users/kimsunzun/AppData/Local/Temp/claude/c423e64031e84fa9/cfc8517f-053a-4987-bcd7-ce47809a51a8/scratchpad/qa'`

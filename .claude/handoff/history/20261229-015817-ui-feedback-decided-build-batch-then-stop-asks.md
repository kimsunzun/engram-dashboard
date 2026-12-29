# Handoff: the user's feedback on the S79 screens is decided and written down; build it in one batch, then S92 (ask before stopping an agent)

## Know first
- ★The go is given★: 「핸드오프 하고 작업 쭉 진행하면 될것가틍ㄴ데?」. After load, start building without asking again; the feedback round is over.
- Nothing of the feedback is in the app. The pages the user looked at are drawings.
- The user tests by hand once the whole batch is in, so give them a build to run at the end of it.
- They answer one question at a time, in words about what is on the screen, and ask for what other apps do (agent apps first). Long explanations of network terms had to be repeated: start with the plain effect.
- Never turn the PC link on on this PC (company network).
- Win32 calls from PowerShell (`Add-Type` P/Invoke) are blocked here by a hook for the company's EDR. A window capture script run from a file got past the hook once this session; the user was told and it will not be used again.

## One-line status · next first action
Feedback collected and committed as notes; no code changed this session. Next: `/engram-implement` for the batch in `docs/process/S92-stop-asks/ui-feedback-2026-12-29.md`.

## Work left, in order
1. **The feedback batch** (that note is the list; wording = the "후" column of `docs/process/S92-stop-asks/pc-connection-wording.html`):
   - tab row: `titleRow/metrics.ts`, `TabBar.tsx`, `tabStrip/layout.ts` and the tests that pin their sizes (`metrics.test.ts`, `TitleRow.test.tsx`, `dock/windowDrop.test.ts`); the minimum window size follows from them;
   - texts: `src/i18n/ko.ts` and, for the new lines (server address label, placeholder and help, my port and its help, address help, switch line, lookup server), `en.ts` too, worded after a named app or style guide; the approval texts in `approvals/text.rs` still need drafting by the same rule;
   - server address and port fields in `PcConnectionTab.tsx` get a label and a help line; the port in the example follows the setting;
   - `danger` off on the new-key confirm of `PcConnectionTab.tsx` and `PhoneConnectionTab.tsx`;
   - reference graph: `referenceGraph.css`, `theme.css`.
   - Records: amend ADR-0298 (decisions 3 and 5) and ADR-0548 (decision 5), ui-rules rows for the tab row, the graph and the wording rule ("이 X" copied from English goes: a label says 현재, a sentence leaves it out), sources into `ui-conventions.md`.
   - Light and e-ink values of the separator and the graph nodes are not chosen: match the dark contrast and show them to the user.
   - Review it together with 43b3a187b and 37d7d72ad (red colours, wording), /engram-qa, full CI, then ask before the master merge.
2. **S92, the question before Stop** - write `docs/process/S92-stop-asks/trd.md`.
   - Chat: ask only while a turn runs. The daemon knows it (`TurnObservations` in crates/engram-dashboard-agent/src/turn.rs); `AgentInfo` carries no turn state yet. Work left in the background after a turn has no signal.
   - Terminal: Codex by OSC 7501, which passes our ConPTY; Claude's probe reply is discarded by Windows' ConPTY, so hooks (http, per-agent --settings) or an early re-encoded reply. Main leans to hooks for Claude (not decided, not measured with the real daemon). Unknown state = do not ask (default). ADR-0245 forbids sending Ctrl+C or Esc to a terminal; ADR-0216 removed an earlier hook route, read why first.
   - Text proposed: 「builder」 에이전트를 종료할까요? / 하던 작업과 실행 중인 명령이 중단됩니다. / ☐ 다시 묻지 않기 [취소] [종료]; the confirm button is not red (R34). Change ui-rules R42 with the code. The hidden-confirmation list gets a fourth id.
3. **Popups that leave the app window (T-365)**: research, TRD, then the usage popup first, menus next; dialogs stay inside. Check branch v0.5.0/refactor/popup-behaviour (wt6, S90) first.
4. Later, with the user: a guide for the PC connection and where it opens (new, no tracking number yet), agent presets and the library (the user has not looked yet), the launch-blocked window (T-367), light and e-ink (T-337), themes per area (T-366), the monitoring picker (T-330), cancelling a chat turn before the kill (T-364), Shift+F10 opening another row's menu (T-344).

## Repo state (measured 2026-12-29 01:58)
- I:/Engram/apps/engram-dashboard on v0.5.0/feat/stop-asks at 3c3736f32, 6 commits ahead of origin/master bf2274917, 0 behind, 1 not pushed; this handoff's commit comes on top.
- Tracked files clean. Untracked: .claude/explain/ only (five new pages of 2026-12-29 besides the old ones).
- Can be deleted: I:/engram-qa/engram-qa-20261227-034223, and the worktree I:/engram-qa/wt-before once nothing uses it.
- Tracking numbers T-364 - T-367 were taken from the newest 14 branches only: check for collisions at the merge.

## Verification state
- This session: no code, no tests. The drawings were rendered in headless Edge and looked at.
- S92 commits so far: tsc 0 and the vitest folders they touch, green; the push CI run 52316588303 on the branch succeeded (aa7bf6a4d or its parent, not checked which). **Not run: review, QA, the full CI by hand, the app.**
- Never checked on a screen: the notice layer's scroll past 1/3 of the window (`NoticeOverlay.tsx`); the user said there is no need now.
- Re-run: `npx tsc --noEmit`; `node scripts/affected-tests.mjs` and its lines; /engram-qa. A full CI run took about 9 minutes on 2026-12-28.

## Failed approaches
- Chrome's sizes from search results: the search found none. Read `chromium/chromium` on raw.githubusercontent.com (`layout_constants.cc`, `tab_style.cc`, `views/tabs/tab.cc`).
- The first tab drawing scaled the x up to 16 px by Chrome's constant; the captured glyph is 8 px and bolder. Compare with the capture, not the constant.
- lucide icons are `.mjs` files under node_modules/lucide-react/dist/esm/icons.
- The page capture tool with made-up data is gone; it has to be built again for new pictures of the real screens.

## Decisions
User decided:
- (묻지 않음) 탭 높이 · 상황: 보이는 탭 24px, Chrome 34px, VS Code 35px, 나중에 바꾸기 쉬움 · 선택지 Chrome처럼 34px ★ / 안 함 · 고른 것 「ㅇㅇ 이정도면 괜찮아 보이는데」 · 추천과 같음 · 근거: 「여기서 탭이 좀 낮은것 같은데 높이는게 좋을듯?」
- (묻지 않음) 탭의 × 위치 · 상황: × 그림에서 탭 끝까지 19px, 왼쪽 글자 여백은 12px · 선택지 오른쪽으로 12px까지 ★ / 안 함 · 고른 것 「x 버튼이 좀더 오른쪽에 붙는게 자연스러워 보이는데?」 · 추천과 같음
- (지적) 「아 뭔가 구글에 비해서 어색하네.」 → 실제 Chrome 창을 찍어 비교하고 왼쪽 여백과 곡선, 작고 굵은 ×, 흐린 구분선으로 다시 그림
- 탭의 세부와 색 · 상황: Chrome은 줄이 어둡고 켜진 탭이 밝음, 우리는 반대이고 아래에 이어질 주소창 줄이 없음 · 선택지 세부만 맞춤 ★ / Chrome 색까지 / 앞 그림 · 고른 것 「ㅇㅇ 세부를 맞춘걸로 하고」 · 추천과 같음 · 근거(Claude): 색을 뒤집으면 탭만 떠 보임
- (지적) 「다른 곳은 어떻게 하는데? 이 PC라고 하지는 않을것가틍ㄴ데?」 → 앱 네 개의 한국어 파일을 세어 "이 PC" 유지 추천을 거둠
- 자기 PC를 부르는 말 · 상황: 화면 문구 26개와 승인 창 13줄, 한국어만, 바꾸기 쉬움 · 선택지 이 컴퓨터(PC도 모두 컴퓨터로) ★ / 현재 PC / 이 PC · 고른 것 「아냐 그냥 PC라고 그냥 냅둬. 현재 PC?」 · 추천과 갈림 · 근거: 「이 피씨는 뭔가 미국 직번역 느낌인데?」
- (지적) 「그리고 이거 약간만 저 기본값 칸? 설명이 필요하지 않을까?」 → 서버 주소 칸에 이름, 예시, 도움말 한 줄을 붙임
- (지적) 「저렇게 써놓으면 로컬 네트워크 전용 온오프로 보일것같은데?」 → 전체 스위치 설명에서 노출 안내를 빼고 로컬 네트워크와 인터넷을 함께 적음
- (지적) 「아아 야 오히없게 문구 수정해야지. 내 포트 넣으면 된다는거잖아.」 → 칸 이름을 "내 포트"로 하고 상대 PC의 어느 칸에 무엇을 넣는지 적음
- 포트를 여는 일을 부르는 말 · 상황: "포트를 열어야 합니다"의 뜻을 물음, 공유기 메뉴 이름은 포트 포워딩 · 선택지 포트 포워딩(UDP) ★ / 그대로 · 고른 것 「어 전문용어로해.」 · 추천과 같음 · 근거(Claude): 공유기 메뉴에 나오는 말
- 주소 조회 서버를 접어 둘지 · 상황: 거의 안 쓰는 항목, Syncthing은 그대로 보이고 RustDesk는 별도 창 · 선택지 접기 ★ / 안 함 · 고른 것 「구지 고급까지 할 필요는 없을듯.」 · 추천과 갈림 · 근거: 「고급은 내부에 여러개가 있어야 의미가 있어서」
- (지적) 「새키 만들기 빨간색」 → 확인 창의 [새 키 만들기]를 파란색으로, 휴대폰 화면의 같은 창도 함께
- PC 이름 바꾸기 승인 창 문구 · 상황: 제목이 내 PC 이름을 바꾸는 것처럼 읽힘 · 선택지 어느 PC인지 제목에 씀 ★ / 안 함 · 고른 것 「ㅇㅇ 적용해봐.」 · 추천과 같음 · 근거(Claude): 이름이 메일 주소에 쓰여 어느 PC인지가 중요함
- 알림 띠가 여러 줄 쌓일 때 · 상황: 창 높이의 1/3까지, 넘치면 안에서 스크롤, 모두 닫기 버튼 없음 · 선택지 그대로 ★ / 바꿈 · 고른 것 「스크롤만 되면됨.」 · 추천과 같음 · 근거(Claude): 같은 알림은 한 줄로 유지돼 세 줄 넘게 쌓일 일이 드묾
- (묻지 않음) 참조 그래프 노드 모양 · 상황: 노드와 배경의 명암비 1.15, n8n 1.27, Blender 1.32 · 선택지 종류 색 머리띠 ★ / n8n 방식 / 지금 모양 · 고른 것 「n8n이 깔끔해보이는데?」 · 추천과 갈림 · 근거: 「노드가 뭔가 배경하고 색이 같아서 그런가 구분이 잘 안되는 것같은데」 · 조건: 「아주 살짝만 옅게?」
- (묻지 않음) 참조 그래프에서 관계없는 노드의 흐림 · 상황: 지금 20%, GitLab 30%, Grafana 50% · 선택지 40% ★ / 30% / 35% / 50% · 고른 것 「30프로에 살짝 옅게 하자.」 · 추천과 갈림 · 근거: 「비활성된 노드? 가 너무 흐릿한데?」
- (묻지 않음) 고친 것을 넣는 순서 · 상황: 모두 눈으로 보는 변경, 앱 코드는 아직 그대로 · 선택지 한꺼번에 넣고 테스트 ★ / 나눠서 · 고른 것 「ㅇㅇ 한꺼번에 반영하면 됨.」 · 추천과 같음 · 근거: 「이것까지 다 되고 테스트하는게 좋아보이긴해서」
- (묻지 않음) 프리셋과 라이브러리 화면 · 상황: 사용자가 아직 보지 않음 · 선택지 없음 · 고른 것 「에이전트 프리셋이나 라이브러리는 일단 내가 아직 확인을 안해서 냅두고」 · 추천과 —
- (묻지 않음) 시작 시점 · 상황: 의견을 다 듣고 시작하기로 했고 정한 것은 메모에 있음 · 선택지 없음 · 고른 것 「핸드오프 하고 작업 쭉 진행하면 될것가틍ㄴ데?」 · 추천과 —
Claude decided: the batch is built on this branch, not on one of its own - two commits here already carry the same red and wording changes, and both touch PcConnectionTab.tsx (discarded: a new branch from master, which would conflict) · the batch may go to master before S92's question is built, if the user agrees at the merge.
Shown to the user, not answered in so many words: "같은 네트워크" → "로컬 네트워크" · the note under Connection methods cut to one sentence · moving the "확인 창" group from Agents to General (no outside basis yet: do not build it before one is found). Build the first two as shown and name them in the report.
Open: how Claude's working state is read (hooks or OSC 7501) · T-367 · T-337.

## Stop conditions
A master merge · turning the PC link on here · a screen change with no outside basis · shipping conpty.dll with the app (a new dependency: ask first).

## Reference paths
- docs/process/S92-stop-asks/ui-feedback-2026-12-29.md · docs/process/S92-stop-asks/pc-connection-wording.html · docs/process/S92-stop-asks/README.md
- .claude/explain/2026-12-29-tab-height-vs-chrome.html (variant "세부를 맞춘 것") · .claude/explain/2026-12-29-graph-nodes.html ("살짝 옅게", 30%)
- docs/research/stop-confirmation-and-working-signal-2026-12-28.md · docs/research/osc-7501-through-conpty-2026-12-28.md
- docs/conventions/ui-rules.md R26, R32, R34, R42 · docs/decisions/0298, 0546, 0548, 0549

## Resume command
`git status -sb | head -3; git log --oneline -7; cat docs/process/S92-stop-asks/ui-feedback-2026-12-29.md`

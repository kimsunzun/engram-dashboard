# S90: the user's feedback on zoom and terminal copy/paste, eight changes agreed; the first is half built

## What to know first
- **The user is annoyed about work that starts by itself**, the 4th time (global feedback of 2026-12-31). Words like 「~하면 될듯」, 「ㅇㅇ」 agree to a direction, they do not start work. While they look at a page or ask, only answer. The eight changes below are agreed and meant for the next session; begin when they say so there. New findings go to `docs/tracking.md`, not into this batch.
- **A terminal reproduces the original, conveniences go into the chat.** It decides every open point about terminals.
- The app may run only so that it does not disturb the user: headless Edge, no window or console on their desktop, never their clipboard, never claude or codex, never their app and daemon (pids 21724 and 7004 on 2026-12-31). `scripts/run-detached.ps1` opens a console: do not use it.
- A test result page goes on the QA list (engram-qa flow, section 4, `result-list.mjs add`), it is no longer opened for the user.
- Say things to them in short plain Korean; they ask many small questions, answer the question alone.

## One-line status · next first action
- Everything of S90 up to 47c06b810 is on master: copy and paste in a terminal, the zoom percentage and default zoom, the quiet time of a streaming chat, three page rules written once, one boot order.
- **Next first action (proposal):** merge origin/master into `v0.5.0/feat/zoom-buttons`, amend the ADRs named below, then finish the zoom box on the 17 steps (changes 1 to 5 together, they touch the same files), then 6, 7, 8.

## The eight changes
Text, quotes and sources: `docs/process/S90-shell-refactor/README.md` "Feedback on the two test result pages". In short: 1 zoom box with [-] [+] [Reset] · 2 Ctrl+wheel · 3 Chrome's 17 zoom steps · 4 the line under "Default zoom" · 5 the number follows the window · 6 a setting that cannot be saved is told in the notice band for 15 s · 7 Copy and Paste leave the terminal's menu · 8 Ctrl+V while a syllable is composed.

What each needs that is easy to miss:
- 1, 2, 4, 5 are begun in 4ec035a73 (`ZoomPercent.tsx`, `zoomWheel.ts`, `zoomPercentStore.ts`, `keybindings.ts` `commandOfKey`). The coder was stopped, so its reasoning is only in the comments; ADR-0595 is the design. The box keeps one size and place in window pixels, so [+] stays under the pointer. It is no popup of the keymap: Esc and typing go to the terminal.
- 3: the steps are `src-tauri/src/layout/zoom.rs` (level -3 to 6, 1.2^level), the saved `zoom_level`, the choices of `zoom.default` (`settings/registry.rs`), `GeneralTab.tsx` `ZOOMS`, `SMALLEST` / `LARGEST` in `ZoomPercent.tsx`, `window.setZoom` / `getZoom` and their help, `prompts/engram-help.md`. No `v*` tag has `zoom_level`: no migration (ADR-0398). At 400 and 500 % the smallest window and the settings page were never looked at.
- 6: the bands are `src/store/failureBandStore.ts` + `FailureNotices.tsx` (one store since 7102b09e3); none goes by itself today. The rows use `useSettingSend` / `ChoiceRow`; also the Agents tab and the PC connection page, which S100 (`v0.5.0/fix/pc-connection-feedback`, another session) is changing: look at its state first.
- 7: `readClipboardText.ts`, `capabilities/clipboard.json`, the plugin in `Cargo.toml`, `pc/run.rs`, `mobile/run.rs`, its tests and licences serve the menu only, as far as a name search shows. Rows of `docs/unverified-tests.md` about the menu go too.
- 8: guess, not traced: `classifyKeydown` (`src/keymap/keyEvent.ts`) passes every key during a composition, xterm takes Ctrl+V, sends the syllable and 0x16, and the end of the composition sends the syllable again. Scene and bytes: T-387, scripts below.
- ADRs to amend: 0578 (steps), 0589 (ten steps; decision 4 is decided now), 0584 (menu), 0548 (place of a failed save); ui-rules R51, R52, settings-ui-conventions 5; tracking T-387, T-388.

## Repo state (measured 20261231-024451, before this handoff's commit)
- wt3: `v0.5.0/feat/zoom-buttons` at 338e012de, pushed, clean; 5 ahead of and 18 behind origin/master (a dry merge was not tried).
- Commits on it: ADR-0595 and its links, 6910b6ca6 docs, **4ec035a73 code: 게이트 미통과** (not reviewed, not run; `npx tsc --noEmit` fails in App.test.tsx, ZoomPercent.test.tsx, GeneralTab.test.tsx), 338e012de docs.
- I: has 112 GB free.

## Verification state
- Run on master's S90 parts: full CI for every merge (last 52639753657), reviews by one model family (the user's setting), checks in a headless browser.
- **Not run:** anything on 4ec035a73. Never tried by anyone for S90: the real window, real keyboard and Korean IME, the real clipboard, claude and codex (rows of `docs/unverified-tests.md`).
- Re-run: `npm test`, `npx tsc --noEmit`, `node scripts/affected-tests.mjs`; CI and merge: `node scripts/integrate.mjs start` / `merge`.

## Failed approaches (do not)
- Reading agreement as an order (see the top).
- jsdom tests hold no real event order of an IME, no focus order, no place on the screen: check in headless Edge. A forced page size larger than the headless window leaves the lower part undrawn and falsifies timing: use the real window size.
- `msedge --headless --screenshot` hangs on this PC; drive it over CDP (`--remote-debugging-port`, started hidden from PowerShell).
- A composition left open in a test makes xterm throw from a timer after the test (8f714fa91): end it in `afterEach`.

## Resume command
`git -C I:/Engram/apps/engram-dashboard-wt3 fetch -q; git -C I:/Engram/apps/engram-dashboard-wt3 status -sb | head -3; git -C I:/Engram/apps/engram-dashboard-wt3 log --oneline -6; git -C I:/Engram/apps/engram-dashboard-wt3 rev-list --left-right --count origin/master...HEAD`

## Decisions
User decided:
- (묻지 않음) 확대 비율 상자를 Chrome처럼 할지 · 상황: 2026-12-29에 숫자만 뜨게 정했고 버튼은 Claude가 뺐음, 화면 부품이라 되돌리기 쉬움 · 선택지 [-] [+] [초기화] 버튼 넣기 ★ / 숫자만 · 고른 것 「어쨋든 크롬하고 동일하게 하면 될듯.」 · 추천과 같음 · 근거: 크롬을 옆에 두고 써 보며 확인함
- (묻지 않음) Ctrl+휠 확대 · 상황: ADR-0578(2026-12-29)이 제품마다 갈린다며 뺐음 · 선택지 없음 · 고른 것 「그리고 난 컨트롤 휠로 확대 축소하는데 그것도 넣음?」 · 추천과 — · 근거: 「난 컨트롤 휠로 확대 축소하는데」
- 확대 단계 · 상황: 1.2배씩 58~299% 10단계라 숫자가 어중간함, 저장 모양은 아직 출시된 적 없음 · 선택지 Chrome 17단계 ★ / 지금 10단계 · 고른 것 「크롬 단계로 하면 될듯.」 · 추천과 같음 · 근거(Claude): 숫자를 보여 주면 100% 근처가 촘촘한 쪽이 자연스러움
- (지적) 「뭔가 말이 이상한데? 구글 마소 애들은 이렇게 안쓰는것같은데? 그리고 단축키도 따로 안내함?」 → [기본 확대/축소] 설명을 VS Code의 공식 문장으로 바꾸고 단축키 안내를 뺌
- 에이전트가 비율을 바꿀 때 떠 있는 숫자 · 상황: 창은 144%인데 상자는 120%로 남음, 드문 경우 · 선택지 보류 ★ / 맞춘다 · 고른 것 「뭔소리야? 동기화 되는게 맞지 않나?」 · 추천과 갈림 · 근거: 「동기화 되는게 맞지 않나?」
- 설정 저장 실패를 어디에 알릴지 · 상황: 지금은 그 줄 아래 빨간 글자가 남음, 같은 날 먼저 「유지해」라고 했다가 다른 앱 조사 뒤 바꿈 · 선택지 위쪽 띠에 한 번, 저절로 사라짐 ★ / 지금대로 · 고른 것 「공용 띠에 기능추가하는거지? 다른데도 그렇게 하면 그렇게 진행해.」 · 추천과 같음 · 근거: 「옵션에서 뭐 넣었는데 에러문구 고정박는건 아무리 생각해봐도 이상함.」 · 조건: 「다른데도 그렇게 하면」
- (묻지 않음) 터미널의 기준 · 상황: 우클릭 메뉴에 복사와 붙여넣기를 막 넣은 뒤 · 선택지 없음 · 고른 것 「터미널은 기능을 좋게하고자 하는게 아니라 그냥 터미널 쓰고싶은 사람 쓰라고 하는거라서 재현이 중요함. 편의는 json에 다 때려박으면 되고.」 · 추천과 — · 근거: 「그냥 터미널 쓰고싶은 사람 쓰라고 하는거라서」
- (묻지 않음) 터미널 우클릭 메뉴의 복사와 붙여넣기 · 상황: 이미 master에 있음, 윈도우 원래 터미널은 우클릭이 메뉴 없이 바로 복사나 붙여넣기 · 선택지 두 항목만 빼고 Engram 메뉴 유지 ★ / 우클릭도 원래대로 · 고른 것 「engram 필수기능만 넣으면 될것같은데.」, 「ㅇㅇ 그럼 우클릭은 지금처럼 engram 메뉴로 유지」 · 추천과 같음 · 근거: 「우클릭 팝업 메뉴는 원래 없잖아」
- 확인 창에 타이틀바를 넣을지 · 상황: 막대가 없어 어색하다고 함, Chrome 방식으로 고른 모양 · 선택지 지금대로 ★ / 막대 넣기 · 고른 것 「ㅇㅇ 알았어. 유지.」 · 추천과 같음 · 근거(Claude): 옮길 수 없는 창이라 손잡이가 할 일이 없음
- 좁은 설정 창에서 299%일 때 값이 잘리는 것 · 상황: 전부터 있던 문제, T-388 (1) · 선택지 보류 ★ / 수정 · 고른 것 「문제  없지 않ㅇ므?  그냥 잘리면 되는거잔항.」 · 추천과 같음 · 근거: 「그냥 잘리면 되는거잔항」
- (지적) 「작업은 안하고 있는거지?」, 「아니 뭔 또 실수하네」 → 동의한 말을 시작 지시로 읽고 띄운 구현 워커를 멈춤, 전역 피드백에 올림(「글로벌 피드백 말이야. 니 함부로 하는거 지시서 수정해야될것같아서.」)
- (묻지 않음) 고치는 일을 어느 세션이 할지 · 상황: 결과 페이지 피드백을 받는 중 · 선택지 없음 · 고른 것 「피드백 다 받고 작업 될때는 핸드오프 하면 될것같음.」 · 추천과 —

Claude decided (told to the user, no objection):
- A wrongly typed value (a port) keeps its line under the field; only a failed save of a setting that applies at once moves to the band. Ground: the person must see which field to mend.
- 15 s for that band: VS Code's. The other bands keep their ✕.
- T-387 (1) is mended although nobody knows whether a real IME sends that order: a real terminal puts the text after the syllable. T-387 (2), blanks doubled on a frozen page, stays: xterm's, rare.
- Over the reference graph Ctrl+wheel stays the graph's (ADR-0595 decision 6).

Open for the user, one at a time, only when they have time for it:
- The button beside the × of a tab whose one slot fills it: a sign before the name without a button (Windows Terminal, recommended), a button in the slot's corner (VS Code), as now. Asked twice, not answered.
- Paste can be unbound but not moved to another key (ADR-0584 decision 5). T-375 (9): go on past a preset that cannot be written when deleting. T-368 (11): an `agent.delete` command.
- The rule change of the global feedback row (2026-12-31) waits for their word; that commit (ba87ef3 in I:/Engram) is not pushed.

## Stop conditions
- Work that is not among the eight; a key or look without a known product behind it; anything on the user's desktop or clipboard; a merge that the permission check refuses.

## Reference paths
- `docs/process/S90-shell-refactor/README.md` · `docs/decisions/0595`, 0589, 0584, 0578, 0548 · `docs/research/zoom-percentage-default-2026-12-30.md` A2, `setting-save-failure-2026-12-31.md` · `docs/tracking.md` T-387, T-388
- Scripts of the checks (may be cleared): `C:/Users/kimsunzun/AppData/Local/Temp/claude/s/484562719692/scratchpad/qa` (terminal), `C:/Users/kimsunzun/AppData/Local/Temp/claude/s/484562719692/scratchpad/qa-zoom` (zoom), `C:/Users/kimsunzun/AppData/Local/Temp/claude/s/484562719692/scratchpad/qa-oneway` (compare two builds).

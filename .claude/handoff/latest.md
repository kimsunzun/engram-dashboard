# Handoff: S100 is in master; one more bundle from the user's feedback, then what is left of the network checks

## Know first
- The user talks item by item and wants no fix started in between: 「너 스스로해야될때는 괜찮은데 나하고 대면할때는 하던건 다 끝나고 해야지.」 While talking: collect. When the talk is over: one bundle, code → review → QA once. This bundle is agreed (「일단 이정도 묶음 기준으로 작업하면되나?」, answered yes): **the next session may start it at once.**
- Do not overdo it (「너무 오버해서 하지 않으면」). The last session read one sentence of the user too widely and changed a layout nobody asked for.
- 「모르는거 있으면 물어보고.」: a doubt about the still-page rule is asked, not decided.
- Company PC: never turn the PC link on. QA windows come up on the user's desktop: say so in one line before a GUI run.
- The user explains well when things are said plainly: short, with what one presses and sees.

## One-line status · next first action
S100 (PC connection page, settings window) is merged into master (dc60b6e12). The feedback on its result page is decided. Next: `docs/process/S100-pc-connection-page/feedback-round.md`, "To do" 1 – 7, as one bundle: a coder on the unfinished commit 89bfe4bb5 (or back to 855f9bbc6), then review (light is enough: page only), QA with GUI, the result page, CI, merge into master (the user left the S100 merge to us, 「머지는 알아서하고」; tell them when it is done).

## After the bundle
S100 came out of the user's network test with two PCs at home (a new ID key locked everything). The user says that test is mostly done (2026-12-30 「일단 집에서 네트워크 테스트는 어느정도 됐음」). Told them what is still worth a look by hand, in this order: (1) with a new build on both PCs (app and daemon together: PROTOCOL_VERSION 18, peer catalog version 7) a new ID key with the link on, and a removed PC showing under PCs nearby again; (2) two PCs on different networks: they connect over the relay and come back after a change of network; (3) a real phone. The other `home` rows of `docs/unverified-tests.md` are details; which of them the user has already seen is not known: ask before crossing any off.

## Repo state (measured 2026-12-31 01:02)
- I:/Engram/apps/engram-dashboard on v0.5.0/fix/pc-connection-feedback, cut from master dc60b6e12; 8 commits ahead of origin/master, 0 behind; pushed (this handoff's commit comes on top).
- Commits: 59038ff3e Edit… while off (review pending) · 913103e8a T-393 · 8246e561c, 855f9bbc6 ADR-0592 · 89bfe4bb5 **unfinished, 게이트 미통과** · 4b6913fe4 the work list.
- Untracked: .claude/explain/ (captures of 12-29, a PC name on some; do not commit).
- I:/Engram (another repository, master): local commits of mine on skills/engram-implement/feedback.md and insights/decisions.md, not pushed.
- Other sessions: wt2 = S102 light windows (waits for S100's placement code, which is in master now; the user told them), wt3 = S90, wt-factory = decision pages. The user's own app runs from wt2: never stop it.

## Verification state
- S100 as merged: full CI green (run 52689784552 at 2d852ed4b); QA with GUI at b09c88bf3 PARTIAL, nothing failed (a window coming to the front was not measurable in a locked session). After merging S101 the app was not started again.
- 59038ff3e: 1634 tests of the settings, i18n and shared UI folders, tsc. Not reviewed, not seen in the app.
- 89bfe4bb5: tsc only.
- With the PC link on: nothing, ever (rows `home …` in docs/unverified-tests.md).
- Re-run: `npx tsc --noEmit` · `npx vitest run src/slots/settings src/i18n src/components/ui` · heights: copy `docs/process/S100-pc-connection-page/capture-harness` to a scratch folder, `node shoot.mjs heights`.

## Failed approaches
- One coder for a large unit and its fix rounds: it died at about 910k tokens ("Prompt is too long"). New coder per round once a worker is past 500k.
- `git diff --name-only` through the REPL's shell mixes "LF will be replaced" warnings into the list; use `-c core.safecrlf=false` and `2>/dev/null` before making a snapshot from it.

## Decisions
User decided:
- (묻지 않음) 꺼진 상태에서 [편집…]을 막을지 · 상황: 결과 페이지에 [편집…]만 꺼진 것으로 나옴, 조사하니 목록을 남기는 제품은 편집과 제거를 둘 다 열어 둠 · 선택지 다른 제품처럼 열어 둠 ★ / 지금처럼 끔 · 고른 것 「어쨋든 관행 따라해봐 이건」 · 추천과 같음 · 근거(Claude): 이름과 주소는 저장된 정보라 연결과 상관없음
- (지적) 「내가 얘기한건 텍스트가 길어지면 그냥 밑으로 내려야지 레이아웃을 왜 변경하냐고」 → 연결하려는 기기를 한 줄로 모으고 근처 PC를 고정 상자에 넣은 것을 전처럼 목록으로 되돌리기로 함
- 글자가 바뀌어도 스크롤은 그대로라는 룰을 앱 전체에 적용할지 · 상황: 지금은 설정 화면에만 있는 룰, 기존 화면은 뒤지지 않고 새로 만들거나 고칠 때부터 적용, 채팅과 터미널은 제외 · 선택지 앱 전체 ★ / 설정 화면만 · 고른 것 「그거 기준으로 앱 전체 적용하면 될듯. 구글 룰 잘 따르면 될것같아.」 · 추천과 같음 · 근거: 「텍스트가 2줄된다고 스크롤이 바뀌는건 이상한거 아냐?」 · 조건: 「모르는거 있으면 물어보고.」
- 목록 파일이 밖에서 바뀌면 뜨는 Windows 알림 창을 없앨지 · 상황: Microsoft 지침으로는 급하지 않은 일에 닫아야 하는 창은 맞지 않음, 앱을 켜면 앱에서 다시 물음 · 선택지 없앰 ★ / 그대로 · 고른 것 「그래 그냥 놔두자.」 · 추천과 갈림 · 근거: 「이미 만들었는데 구지 뺄 필요는 없으니깐.」
- (묻지 않음) 시작 중 문구의 자리 · 상황: 이름 바로 옆은 VS Code와 JetBrains, 오른쪽 끝은 Zed와 Syncthing · 선택지 이름 바로 옆 ★ / 오른쪽 끝 · 고른 것 「사실 이름에 붙는게 좋아보이긴하마.」 · 추천과 같음 · 근거: 「각각 구분할수있으면 좋으니」 · 조건: 「실시간으로 뜨는 문구도 있을거아냐 나중에 정리하자」
- (묻지 않음) 사용자와 얘기하는 동안 나온 수정을 언제 시작할지 · 상황: 결과 페이지를 항목별로 얘기하는 도중에 Claude가 지적 하나를 듣고 코더를 띄움 · 선택지 없음 · 고른 것 「너 스스로해야될때는 괜찮은데 나하고 대면할때는 하던건 다 끝나고 해야지.」 · 추천과 — · 근거: 「너 QA 까지하면 한프로세스를 최대한 무겁게 하는게 좋잖아.」
- (묻지 않음) S100의 master 머지를 언제 할지 · 상황: CI 전체 검사 통과, 결과 페이지 피드백은 아직 받기 전, 다른 세션이 이 브랜치의 창 위치 코드를 기다림 · 선택지 지금 머지 / 피드백 뒤에 머지 ★ · 고른 것 「머지는 알아서하고」 · 추천과 미상
- (묻지 않음) 다른 PC의 에이전트를 이 PC에서 보는 기능(T-385)의 범위 · 상황: 지금 두 PC는 메일과 에이전트 목록만 주고받음, 큰 주제라 PRD가 필요함 · 선택지 없음 · 고른 것 「네트워크 화면전송은 입력까지 되야되긴함.」 · 추천과 — · 근거: 「우리 여러 에이전트 모니터링 및 컨트롤 되게 하는걸로 했잖아.」 · 조건: 「큰 주제면 나중에 나랑 작업하면 될듯.」
- 설정 창의 크기 · 상황: 720 × 500으로 메인 창과 떨어져 열렸음, 크기별 그림을 봄 · 선택지 970 × 750 ★ / 900 × 700 / 1100 × 850 · 고른 것 「970 × 750 가 좋아보이고」 · 추천과 같음 · 근거(Claude): 설정 내용이 더 넓어지지 않는 폭
- 설정 창을 닫았다 다시 열 때의 자리 · 상황: 제품마다 갈림, 메인 창을 자주 옮김 · 선택지 다시 가운데 ★ / 옮겨 둔 자리 · 고른 것 「ㅇㅇ 다시 가운데로 열고」 · 추천과 같음 · 근거(Claude): 옮겨 둔 자리를 기억하면 메인 창과 동떨어진 곳에 뜸
Claude decided, shown to the user, defaults stand (T-390): a window snapped to half the screen counts as the size a person gave it · "Not this run" keeps silencing its kind after a yes · the accept question with three PCs scrolls · [Add PC] grey without a reason on an empty list.
Open, does not block the bundle: **the colour of the focus frame** (item 6 of the result page, ADR-0588). Grey was Claude's choice, not the user's; the user only disliked the blue (「저 사각박스 파란색인거 맘에 안드네」) and on 2026-12-31 asked how others do it (「칸 테두리 회식으로 한다고 했었나? 이거 다른곳은 어떻게 하고 있나 확인해봐.」). Told them, sources opened again that day: a coloured line is the most common (Windows Terminal 2 px accent colour, kitty and tmux green), a neutral one only in Blender, dimming the others in Ghostty (0.7) and WezTerm (0.8), VS Code marks the tab on top in blue, Zed nothing by default; recommended to keep the grey. No answer yet when this was saved: the built grey stands; if they choose something else, take it into the bundle.
Item 5 (copy button) was not commented on: a plain bug fix.

## Stop conditions
Turning the PC link on · stopping the user's own app · a doubt about how far the still-page rule goes.

## Reference paths
- docs/process/S100-pc-connection-page/feedback-round.md (the work) · trd.md (Implemented) · test-result.html · capture-harness/
- docs/decisions/0586, 0592 · docs/conventions/ui-rules.md R31, R55 – R58 · docs/tracking.md T-385, T-390, T-393
- docs/research/still-pages-and-active-pane-2026-12-30.md part 1 (web.dev, Angular Material)

## Resume command
`git fetch && git switch v0.5.0/fix/pc-connection-feedback && git status -sb | head -3 && git log --oneline -7`

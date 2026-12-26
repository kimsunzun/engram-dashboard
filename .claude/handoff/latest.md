# S75 mobile client — structure approved; next session does the shell folder split, the Android port and the phone link without further questions

## What to know first
- **The user has approved stages 1 to 3 in advance** ("no need to talk with me up to there, do all of it"), to start after this handoff. When the user loads this and says to go on, do not stop at stage ends or ask for a TRD approval; the CLAUDE.md order (TRD → user decision → implementation) is covered by that approval. The TRD and the PRD+TRD review themselves are still done (`/engram-implement`).
- Nothing is merged to master in this topic without asking: the user was told so. (Another session recorded on 2026-12-27 that the user lets finished work be merged without a question; it is not in the global rules yet. Ask.)
- No code exists yet. This branch holds documents only.
- The user reads pictures, not prose: explain with screens and diagrams in HTML, one question at a time, and call things by the app's own words (slot, tab, "앱 연결"). Do not start work while the user is still talking it over; wait for a clear go.
- Another session is changing the PC UI (S79, branch `v0.5.0/feat/chrome-ui`, docs/TRD stage when last looked at: tokens, shared parts, settings, approval, tree). Do not move files under `src/` until it is in master. `src-tauri/src/` is free as far as seen; look at the other worktrees before moving files.
- Never delete `engram-dashboard-wt2/target` as a whole: a running Engram app and its data (`target/release/data`) were in it (from the previous handoff, not re-checked).

## One-line status · next first action
- Status: research, UI proposals and the structure are done; structure approved; implementation not started.
- Next: (1) merge origin/master into this branch — a trial merge showed one conflict, `.claude/handoff/latest.md` (keep ours); the docs folders moved on master (`docs/reference/` is gone, `ui-conventions.md` is under `docs/conventions/`), so check that our rows C22–C30 land there and do not repeat numbers added since. (2) Cut an implementation branch (proposed `v0.5.0/feat/mobile-client`, commits `S75:`) per `docs/workflow/branch-commit.md`. (3) ADRs for the decisions below. (4) TRD for stage 1, review, then code.

## The four stages (approved order)
1. **Folders and structure.** Gather PC-only shell code under `src-tauri/src/pc/` (tray, chrome, sign_in, spare, tab_drop, discovery, launch-block and pop-out windows, starting and stopping the daemon); split the window-handling parts out of `layout/`, `state/`, `daemon_client/`, `commands/`. PC behaviour unchanged, proven by tests and a real run. No new crate. `src/pc/` (title row, window buttons, tab drag between windows, pop-out pages) follows after S79.
2. **Port.** `src-tauri/src/mobile/`, Android build, the PC screens as they are; long press = right click, one tap = double click.
3. **Link.** Phone → daemon over iroh with the PC app's own messages; the settings tab's "App connection" section (today a dimmed "Coming soon"); connecting by pasting the PC's ID and pressing Add on the PC; revoke per phone; phone access off by default; reconnect; an in-app picker for folders on the PC. One PC at a time.
4. **Mobile screens and functions** — with the user again: first screen, tabs and slots, several PCs on one screen, QR, notifications, data use. Proposals wait in `ui-proposals.md`.

## Facts read in the code (master 642cc870, nothing run)
- Shell seams: `Dialer` / `Listener` (transport `link.rs`), `EndpointSource` (`daemon_client/link/endpoint.rs`; its `Endpoint` carries a `ws://` address and a process identity, and `verify_server` checks the OS account — all PC-only ideas), `DaemonEnsure` (`daemon_client/start.rs`), `WindowHost` / `WindowControl` (`layout/`).
- Daemon: `conn_port.rs` `ConnectionHandler` is free of the carrier; the accept loop `link/server.rs` is written against `WsListener`; the first frame is a token and the protocol version (`link/auth.rs`). `PROTOCOL_VERSION` = 15, exact match.
- The iroh adapter takes one ALPN per endpoint (`IrohConfig::alpn`, `engram/peer/1` today): phone and PC links need two on one endpoint, or another endpoint. The peer link carries mail and the agent directory only.
- The approval questions go to "the app" while any connection is subscribed to the peer state (`ask_user.rs`, `peer_state.rs`): a connected phone must not count, or a PC question would leave the PC's screen.
- PC-bound functions of the page: `os_pick_folder` (new agent, preset workspace, library folder add / change), `os_open_path`, `os_reveal` (`commands/local_os.rs`). `StopDaemon` over the phone link should be refused: the phone cannot start it again.
- Already there for mobile: `cfg_attr(mobile, tauri::mobile_entry_point)` in `lib.rs` and the staticlib / cdylib crate types. The tauri feature `tray-icon` and the plugins single-instance and autostart are unconditional.
- Data use (deferred): see README "Open".

## Repo state (measured 20261227-042016)
- Branch `v0.5.0/docs/mobile-client-survey` at 8f59ed42, pushed; 44 behind and 10 ahead of origin/master before this handoff commit. Docs only.
- Uncommitted on purpose: `.claude/explain/2026-12-22-mobile-usage.html`, `2026-12-24-mobile-slots.html`, `2026-12-27-mobile-ui-proposals.html` — they embed other products' store screenshots and the repository is public.
- Nothing is running. The page template and cropped screenshots are in the session's temp folder and may vanish; the finished HTML holds everything.

## Machine (checked 2026-12-27)
- `ANDROID_HOME` = `C:\Users\kimsunzun\AppData\Local\Android\Sdk`, NDK 27.2.12479018 and 21.4.7075529, build-tools up to 34.0.0, platforms 28 / 31 / 33 / 34, `JAVA_HOME` = Android Studio's jbr (17), `NDK_HOME` unset.
- Missing: Rust Android targets, an emulator system image. The user was told both get installed and agreed to go on.
- Free disk: I: 287 GB, C: 91 GB.

## Verification state
- Run: key citations of both new surveys re-opened by main; the HTML pages rendered with headless Edge and looked at. Documents only, so no re-run command.
- Not verified: no cross-family review on the surveys; no other app was run; whether the shell builds for Android; iroh on a phone with our code; Korean typing in the terminal and long chats in the phone WebView; how many shell files stage 1 touches.

## Failed approaches
- Asking about the UI with lists and tables in chat: the user could not follow. Other apps' real screens beside our drawing worked.
- Drawing the PC tree as the phone's first screen: 「뭔가 이쁘지 않은데」. Three alternatives (cards per root agent, a messenger-like list, the PC tree) were about to be drawn when the topic was postponed to stage 4.
- `git show origin/master:<path>` with a dot folder fails in Git Bash (path conversion): set `MSYS_NO_PATHCONV=1` and `MSYS2_ARG_CONV_EXCL='*'`.

## Resume command
- `git -C I:/Engram/apps/engram-dashboard-wt-mobile fetch && git -C I:/Engram/apps/engram-dashboard-wt-mobile status -sb && git -C I:/Engram/apps/engram-dashboard-wt-mobile log --oneline -3`

## Decisions
### 사용자가 정한 것
- PC에서 만든 탭을 폰에도 보일지 · 상황: 탭은 PC 앱이 저장함, 폰 앱은 아직 없음 · 선택지 기기마다 따로 ★ / PC 탭을 같이 보기 · 고른 것 「pc에서 만든 탭은 폰에 안보여도됨. 어차피 저장도 공유못하잖아.」 · 추천과 같음 · 근거: 「어차피 저장도 공유못하잖아」
- 폰과 태블릿을 무엇으로 나눌지 · 상황: 숫자는 앱마다 다름, Android 기준은 600 · 840 · 선택지 앱 화면 크기 ★ / 기기 종류 · 고른 것 「니말대로 해상도 기준? 으로 나누는건 맞는데」 · 추천과 같음 · 근거(Claude): Android 공식 문서가 기기 종류가 아니라 창 크기로 정하라고 함
- (묻지 않음) UI 제안을 보는 형식 · 상황: 제안 리스트를 채팅 표로 냄 · 선택지 없음 · 고른 것 「저거 기준으로 다른곳은 어떻게 되어있고 우리는 어떻게 하는지 추천리스트 다 해줘봐.」 · 추천과 — · 근거: 「어차피 글만 봐서 몰라.」
- (묻지 않음) 이 세션이 맡을 범위 · 상황: 다른 세션이 PC 앱 UI를 고치는 중 · 선택지 없음 · 고른 것 「넌 UI는 수정한다는거 가만하고, 모바일 UI 및 기능 자체에 집중하면 될듯.」 · 추천과 —
- (묻지 않음) 만드는 순서 · 상황: 2026-12-24에는 시스템 구조, UI, 작업 순으로 정했음, 첫 화면 시안이 마음에 들지 않는 상태 · 선택지 PC 화면과 통신을 먼저 옮기고 모바일 UI는 나중 / 안 함 · 고른 것 「일단 pc에 있는거 모바일로 그대로 이식한다음에 통신 딱 다 되게 해놓고, 그 이후에 UI나 스텝 시스템? 설계하는 방법은 어떰?」 · 추천과 — · 근거: 「어차피 토큰이 남긴해서.」
- 이식과 통신을 어디까지 묻지 않고 할지 · 상황: 프로젝트 규칙은 설계 승인 뒤 구현, 통신은 밖에서 PC로 들어오는 길을 여는 일 · 선택지 빌드 시도와 통신 설계 초안까지 ★ / 끝까지 전부 · 고른 것 「이건 취향이 아니라 동일하게 구현하는거니 거기 까지는 나하고 얘기할 필요없이 전부 하면 됨.」 · 추천과 갈림 · 근거: 「이건 취향이 아니라 동일하게 구현하는거니」 · 조건: 「다 얘기 끝나면 핸드오프 한다음에 쭉 진행하면 될듯.」
- 모바일 구조 · 상황: 코드 없음, 폰은 PC마다 직접 iroh로 붙고 PC 앱과 같은 메시지를 씀, 셸은 pc/ · mobile/ · 공용으로 나눔 · 선택지 이 구조 ★ / 다시 그림 · 고른 것 「ㅇㅇ 아키텍처 확인만 하면 될듯.」 · 추천과 같음 · 근거(Claude): 데몬이 접속을 받는 부분과 처리하는 부분이 이미 나뉘어 있어 입구만 더하면 됨
- 구조 정리와 이식 중 무엇을 먼저 할지 · 상황: 조금 전 이식을 먼저 하기로 했다가 되돌림, 셸 여러 곳에 PC 전용 코드가 섞임 · 선택지 구조 정리 먼저 ★ / 이식 먼저 · 고른 것 「일단 폴더 및 구조 정리는 확실하게 해야지」 · 추천과 같음 · 근거(Claude): PC 전용 코드를 떼어 내야 Android로 빌드할 수 있음
- 새 폰 등록과 다른 PC 연결 승인을 PC에서만 할지 · 상황: 등록한 폰은 PC 앱이 하는 일을 다 할 수 있음, 폰을 잃어버리면 주운 사람이 자기 폰을 더 등록할 수 있음 · 선택지 PC에서만 ★ / 폰에서도 · 고른 것 「ㅇㅇ 맞긴한데」 · 추천과 같음 · 근거(Claude): 잃어버린 폰을 끊은 뒤에도 남는 길을 막음
- 화면 쪽(src/) 폴더 정리 시기 · 상황: 다른 세션이 설정과 트리까지 UI를 고치는 중(S79), 같은 파일을 옮기면 충돌함 · 선택지 저쪽이 끝난 뒤 ★ / 셸과 같이 · 고른 것 「그부분은 너가 알아서 판단하면됨. 저쪽 리펙토링 하고 작업하던지.」 · 추천과 같음 · 근거(Claude): 충돌을 피함
- 폰을 PC에 연결하는 방법 · 상황: 설정의 PC 연결 탭에 「앱 연결 (준비 중)」 자리가 비어 있음 · 선택지 QR 찍기 ★ / PC끼리처럼 설정에서 ID로 연결 · 고른 것 「첫 페이지는 그냥 pc 같이 뜨고, iorh 옵션? 에서 그냥 똑같이 연결하면되나? 일단은?」 · 추천과 갈림 · 조건: 「일단은?」
- (묻지 않음) 폰의 데이터 사용량 · 상황: 숨은 탭도 계속 받고 다시 붙으면 처음부터 다시 받음, 구독과 받는 시작점만 바꾸면 됨 · 선택지 없음 · 고른 것 「졸려서 그러는데 이건 리펙토링 가능한 부분이면 이후에 수정하면 될듯.」 · 추천과 — · 조건: 「리펙토링 가능한 부분이면」
- (지적) 「html 보고 있는데 PC : 작업 탭 하나에 세칸? 그냥 기존 pc는 슬롯추가추가 하는거잖아.」 → 그림에서 "칸"을 "슬롯"으로 바꾸고 PC 비교 그림과 배치 지도를 뺌
- (지적) 「대충하지말고 html 로 줘」 → 채팅에 쓴 구조도를 그림 네 장짜리 HTML(`structure.html`)로 다시 만듦
- (지적) 「아니 얘기 결정되고 핸드오프 하자니깐 아직 얘기 다 안됐잖아.」 → 시작하던 작업을 멈추고 얘기를 끝낸 뒤 핸드오프함

### Claude decided
- Shell first, `src/` after S79 (left to Claude by the user). Discarded: both at once — the same files are being changed.
- No new crate for the shared shell code at first; folders inside `src-tauri/src/`. Discarded: a shared crate (the 2026-12-24 proposal) — more moving for the same split.
- One PC at a time in stage 3; several PCs on one screen in stage 4, because the PC app has no screen for it.
- "Other PCs" and "App connection" stay separate lists: the rights differ (mail against everything the app does).
- The size rule is for the mobile build only; a narrow PC window keeps its splits (9 of 12 desktop apps read do the same). Told to the user, not answered.

### Open
- The phone's first screen and the other proposals of `ui-proposals.md` · data use · notifications when the app is closed · whether iroh's public relay is enough (its log showed rate limiting three times in the two-PC test, T-303).

## Stop conditions
- Merging to master · a finding that the approved structure cannot hold (for example the shell cannot be built for Android without a separate app) · anything that would open phone access by default or without the Add on the PC.

## Reference paths
- `docs/process/S75-mobile-client/README.md` · `structure.html` · `ui-proposals.md`
- `docs/research/narrow-desktop-window-and-breakpoints-2026-12-27.md` · `mobile-ui-elements-2026-12-27.md` · `mobile-client-survey-2026-12-13.md`
- On master: `docs/architecture.md` · `docs/workflow/branch-commit.md` · `.claude/skill-bindings/implement.md` · `docs/tracking.md` T-183, T-11, T-151, T-303

# S75 mobile client - the phone app is in master with every basic function; next: the user looks at the captures, then the real work on the phone's screens begins

## What to know first
- **S75 stages 1 to 3 are done and merged:** 6b576e2ba on origin/master, 2026-12-28 13:49. Nothing is running, nothing is pending from this session.
- **The user has not started judging the look.** They look at the captures only as a check ("그냥 확인차"), then go on to "다음작업(이제 본론)". What exactly that is was not said; the layout made for a phone (instead of the PC's page drawn narrow) is the likely core - 미검 추정, ask in one line.
- **Master moved on by 40-odd commits (S90 shell and page refactor, done by the session in wt3), and it touched the phone's code too** (src/device, src-tauri/src/mobile, settings dialogs, popups). Read master's files, not this worktree's.
- **This PC is on a workplace network.** No switch or connection method of PC or phone linking is ever turned on here; link tests run on 127.0.0.1 only (debug daemon with ENGRAM_DEV_PEER_LOOPBACK=1, firewall inside the emulator before the app starts: docs/workflow/android.md). Look at the started daemon's environment: a coder lost the variable once.
- **Load:** the user works on this PC. One agent that builds or runs full tests at a time (global rule since 2026-12-28), CARGO_BUILD_JOBS=3, vitest --maxWorkers=4, below-normal priority. 14 linkers at once made the PC stutter.
- A real phone is plugged in now and then ("unauthorized"): never address it, name the emulator in every adb call. The user tries the real phone, at home.

## One-line status and next first action
- Merged; tracking session and refactor session were told (messages sent 2026-12-28 13:50).
- **Next:** ask what the user saw in the captures (I:/engram-spike/s75-qa/final/captures.html, 23 phone and 4 PC pictures) and what comes first of docs/process/S75-mobile-client/rework-notes.md. Then a new topic: number from docs/workflow/branch-commit.md, a branch from origin/master (this branch is merged, do not go on in it), PRD / TRD, **mocks as HTML beside other apps before any screen is coded** (ui-rules "How a screen change is worked"; the user decides from pictures, not from text).
- Material that exists: `.claude/explain/2026-12-27-phone-link-and-touch-mocks.html` (5 items with alternatives) and `2026-12-27-mobile-ui-proposals.html` (13 items) in this worktree, uncommitted on purpose; docs/process/S75-mobile-client/ui-proposals.md; docs/research/mobile-ui-elements-2026-12-27.md, narrow-desktop-window-and-breakpoints-2026-12-27.md.

## Repo state (measured 20261228-222131)
- I:/Engram/apps/engram-dashboard-wt-mobile · v0.5.0/feat/mobile-client at db12358e2 before this handoff commit, pushed. Two docs commits are **not in master**: db12358e2 (two lines in rework-notes.md) and this handoff. Uncommitted: the four HTML pages in .claude/explain.
- I:/Engram/apps/engram-dashboard-wt-mobile-daemon · v0.5.0/feat/mobile-client-daemon at 7849f558e: all of it is in master, clean; the worktree is no longer needed (not removed). Branch v0.5.0/feat/mobile-client-screens: merged, its worktree is gone.
- `target/` of both worktrees was deleted at this handoff (116 GB and 86 GB): the next build is cold. I: has 213 GB free.
- origin/master 33ac175cb when measured, its CI run 52303308909 still in progress.
- Worktree I:/i/engram-spike/s75-android is a leftover of the first spike; removing it was refused by the safety check earlier, the user has the command.

## Verification state
- Full CI run 52223744575 passed at 820456daa; only documents changed between it and the merge. Suites before: daemon 1642, shell 2696, agent 1727, page 6420.
- Last QA: PASS, one rough pass by the user's word, emulator (Pixel 6, 1080 x 2400, API 35) and PC app: I:/engram-spike/s75-review/qa-final-report.md.
- Reviews: each piece, then the whole deep by two families (Claude in three areas, Codex once), last re-review by Claude alone: PASS. Texts in I:/engram-spike/s75-review (whole-*.md, final-lead.md).
- **Not verified:** a real phone, relay, Same network between devices, a slow line, any other screen size, tablets, light and e-ink themes on a phone, iOS. The APK for the user's phone was built and its signature checked, never started: I:/engram-spike/s75-apk/engram-dashboard-s75-592148ae3-arm64-debug.apk. **The PC app must be a build of the same master** (equal protocol number); the user was offered an installer and did not answer.
- Re-run: `cargo test -p engram-dashboard`, `cargo test -p engram-dashboard-daemon -- --test-threads=4`, `npm test`, `npm run android`.

## Failed approaches
- One reviewer for the whole task: "Prompt is too long" at the start, because it printed whole diffs. Split by area and forbid printing a diff file whole.
- A coder with 970 calls ran out of context at its last step; its report was saved only because it wrote the file first. Ask for the report file early.
- Waiting for another topic to reach master before starting: not needed, merging its branch early cost less.
- The terminal's half letters on the emulator are its WebGL, also in a page without a terminal (coder's finding): do not hunt them in our code before a real phone shows them.
- Test `a_local_address_change_makes_only_the_waiting_pcs_dial_now` failed once in CI by a race in the test; fixed on master.

## Resume command
- `git -C I:/Engram/apps/engram-dashboard-wt-mobile fetch && git -C I:/Engram/apps/engram-dashboard-wt-mobile log --oneline --first-parent -5 origin/master && git -C I:/Engram/apps/engram-dashboard-wt-mobile status -sb | head -6`

## Decisions
### 사용자가 정한 것
- (묻지 않음) 만드는 방식 · 상황: 휴대폰 등록 방식과 화면 모양이 안 정해짐, 연결 코드 QA 중 · 선택지 기본 기능을 임시로 다 만들고 나중에 한꺼번에 고침 / 등록 화면은 방식을 정한 뒤에 만듦 ★ · 고른 것 「일단 할수있는건 임시로하고, 나중에 한꺼번에 리팩토링 하는 방향으로 하자.」 · 추천과 갈림 · 근거: 「어차피 리펙토링은 UI 위주일테니 기본기능은 다 얹으면 될것같음.」
- (지적) 「야야 일단음.. 인증이 어떻게 해야될지 결정이 안됐는데?」 → 정해진 것으로 적었던 휴대폰 등록 방식(ID 붙여넣기 + PC에서 추가)을 미결정·임시로 고쳐 적음
- (묻지 않음) 알림 코드의 자리 · 상황: 모바일 전용 기능을 따로 나누자는 얘기 중, 알림은 아직 없음 · 선택지 무엇을 알릴지는 공용이고 띄우기만 기기별 ★ / 모바일 전용 모듈 · 고른 것 「알림이란게 난 푸쉬 알림말한거긴한데 윈도우에서도 그런 행위 자체는 있어야되니 어쨋든 공용으로 한다는거지.」 · 추천과 같음 · 근거: 「윈도우에서도 그런 행위 자체는 있어야되니」
- (묻지 않음) 마지막 확인의 범위 · 상황: 전체 리뷰 중, QA 시작 전 · 선택지 없음 · 고른 것 「ㅇㅇ 휴대폰은 내가 확인할테니 에뮬레이터만 돌리면됨. … 러프하게하면하면 되는데」 · 추천과 — · 근거: 「왜냐하면 리펙토링하고 다시 테스트할거잖아.」 · 조건: 「근데 내부 기능? 들은 제대로 체크하는게 맞긴한데」
- (묻지 않음) 중간 결정을 묻지 않고 진행 · 상황: 리뷰 지적 수정과 QA가 남음 · 선택지 없음 · 고른 것 「ㅇㅇ 쭉쭉 진행해. 어차피 완료되면 대강 한번 확인한다음에 리펙토링 할거니깐」 · 추천과 — · 근거: 「바빠서 컨트롤할 시간없어서 대충 너가 먼저 만들라고 하는거.」
- (묻지 않음) 휴대폰 작업을 master에 넣는 순서 · 상황: 이 브랜치가 아직 master에 없던 크롬 스타일 화면을 품고 있음 · 선택지 CI 통과하면 크롬 스타일 화면까지 함께 넣음 ★ / 그쪽이 먼저 들어간 뒤 이어서 넣음 · 고른 것 「일단 저쪽 크롬 스타일 화면은 머지중이야. 그거 되면 너가 이어서 하던지.」 · 추천과 갈림 · 근거: 「저쪽 크롬 스타일 화면은 머지중이야.」
- (묻지 않음) 끝난 뒤 전달할 곳 · 상황: 트래킹 세션과 리팩토링 세션이 따로 열려 있음 · 선택지 없음 · 고른 것 「ㅇㅇ 알아서 하고, 다 하면 트레킹하고 리펙토링? 쪽에 전달하면 될듯?」 · 추천과 —
- 여러 화면 크기로 캡처를 더 찍을지 · 상황: Pixel 6 크기 하나로만 시험함, 화면은 곧 다시 만들 예정 · 선택지 지금 찍음 ★ / 안 함 · 고른 것 「완성된걸 보는게 아니고 그냥 확인차 보는거임.」 · 추천과 갈림 · 근거: 「완성된걸 보는게 아니고」
- (묻지 않음) 핸드오프 시점 · 상황: master에 들어갔고 다음은 새 작업 · 선택지 없음 · 고른 것 「이거 확인하고 다음작업(이제 본론)으로 넘어가면 될듯 넌 핸드오프 하면 될것같은데 동의?」 · 추천과 —

### Claude decided (told to the user, listed in rework-notes.md)
- Settings on a phone keep the PC's two columns, states stand in the notice band, menus open where pressed: the forms closest to the PC app, chosen from the mocks because the screens are redone anyway.
- One tap on an agent opens it: the slot that shows it, else a free slot, else a new tab (R43). Grounds: a tap opens a conversation in the phone apps read; before, nothing happened on a running agent.
- ADR-0563: a phone never holds an agent back while the PC's app views it. Grounds: a sleeping phone stopped the PC's terminal for about 20 s. Discarded: S87's cut of the link (loops on a slow line).
- "Allow phones to connect" turns Same network on (ADR-0552 decision 5), following the user's rule for the PCs' switch.
- "No internet connection" over a live link shows after 3 s without an answer (unverified value).

### Open
- How a phone is registered and proves itself · notifications (push to a closed iOS app needs a server and meets ADR-0392) · the terminal's size on a phone (ADR-0555 Proposed, T-326) · a viewer that is slow and alone (T-349) · the phone's first screen, one slot per page, several PCs, data use.
- Two lines on pc/ and mobile/ in CLAUDE.md, asked twice, not answered. `applicationIdSuffix ".dev"` is missing in the Android project (ADR-0556 decision 4): who removed it is unknown.

## Stop conditions
- Turning any link on in this network · opening phone access by default · a `v*` tag.
- Before a screen is coded: the user has seen mocks. Before the way of registering changes: the user has decided it.

## Reference paths
- docs/process/S75-mobile-client/rework-notes.md (start here), README.md there ("Direction from the user"), trd-port.md, trd-phone-link.md · docs/decisions/0551 to 0558, 0561, 0563 · docs/workflow/android.md · docs/conventions/ui-rules.md ("How a screen change is worked", R43) · docs/tracking.md T-324 to T-327, T-350 to T-354 · docs/unverified-tests.md, rows S75
- Outside the repo: I:/engram-spike/s75-notes/briefs (all briefs), I:/engram-spike/s75-review, I:/engram-spike/s75-qa

# S90 refactoring: eleven pieces are on master; next: the default shortcuts (item 8), once S91 is merged

## Know first
- Everything started in this session is on master (33ac175cb). No worker, build or CI run of mine is left. The next work is on this branch, `v0.5.0/feat/default-shortcuts` (cut from 33ac175cb, holds only the S90 README and this handoff).
- **Limit the load on this PC.** Builds of several sessions made it unusable for the user. Set: `~/.cargo/config.toml` jobs = 3; user environment VITEST_MAX_WORKERS=4 and RUST_TEST_THREADS=4 (only sessions started since see them: check with `echo $VITEST_MAX_WORKERS`, else put them into the commands). Rule, in global-rules and worker-rules: one agent of a session builds or runs a full test at a time. Prefer the full CI run to a full local run.
- wt2-Tracking owns bugs and tracking items; this line of work is refactoring and shortcuts. Its S91 (branch v0.5.0/fix/screen-bugs, worktree wt5) is reviewed and green and waits for the user's word to merge. Until then do not edit TerminalSlot.tsx, en.ts / ko.ts, RichSlot.tsx, StructuredTextView.tsx, AgentList.tsx, WindowLayout.tsx. Free at once: src/keymap, src/commands/tabCommands.ts. TerminalSlot.tsx also has T-358 coming on their side: ask before touching it.
- The user reads short Korean, answer first, explained by what happens on screen; asks "what is this?" about terms (rustc, cargo, keymap): say it in one line. Do not start app windows without asking: the user works on this PC.

## One-line status · next first action
All merged. Next first action (proposal): check whether S91 is on master (`git merge-base --is-ancestor v0.5.0/fix/screen-bugs origin/master`); then item 8 as settled in `docs/process/S90-shell-refactor/README.md` "Item 8, default shortcuts". Start with an inventory: which of the listed actions have a command, and whether WebView2 takes the keys first (not checked).

## What is on master since 6b576e2ba
| Merge | What |
|---|---|
| 8ccee9476 | one body per layout write, for a click and an LLM command |
| 729361af5 | the shell's command table is src-tauri/src/bus/; no import cycle between the top-level modules, held by tests/pc_boundary.rs |
| 0bd80e99e | src-tauri/src/preset_drafts/ split by subject |
| da7e744fd | base::file::save; a daemon broadcast without an arm does not compile |
| dfc9e6f2b | agent manager.rs split into manager/ |
| 917780440 | one palette block per theme; a colour written elsewhere fails a test |
| 33ac175cb | popups through usePopup (ADR-0566), dialogs through useDialogReturn / useDialogSubmit (ui-rules R44), slot kind table, PC / phone tidy-up |

## Open, in the order proposed (numbers = S90 README)
1. Item 8, default shortcuts.
2. Item 13, a streaming chat renders once per frame: what a user feels most (39 ms per message at 100 turns); needs S91 in.
3. Item 10, one refusal-to-text function; new wording in the library list is visible: show it.
4. T-363, what the dialog focus rule leaves open; "Move under…" and the delete question of AgentList.tsx onto useDialogReturn.
5. Item 14, small ones; T-334 has the daemon's peer table onto CommandTable::plug.
6. T-228 first step (error code and args on AgentEvent::Error), before notifications: system survey F1.
Questions for the user, not urgent: the colour of a failed action (red or amber, show mocks: colour survey F4); the frontend split T-148 (logic survey F1: the library's data layer out of its screen takes 56 cross-screen imports to 19); whether hidden chats may lag; low priority for all builds by a global hook (asked twice, not answered).

## Verification state
- Every merge: review without an open must and a green full CI run. Second attempts: dfc9e6f2b (phone::link_tests::an_endpoint_on_its_way_out_lets_nobody_in, T-362) and 33ac175cb (T-320); neither touches the change. S91 has the fix for T-320 (12e57aa74).
- Reviews were by Claude only (user setting); no cross-family check.
- **Not verified: nothing of 33ac175cb was looked at in the app or on a phone.** The checks are the six S90 rows at the top of docs/unverified-tests.md "To test" (user's decision). Not measured: any performance claim of the surveys; the effect of the build limits.
- Re-run: `node scripts/affected-tests.mjs`.

## Failed approaches (do-not)
- A snapshot tree for a review: copy the real index BEFORE exporting GIT_INDEX_FILE (`I="$(git rev-parse --git-path index)"; cp "$I" x; export GIT_INDEX_FILE=x`). The other order gives an empty index and a diff that deletes the repository.
- The CI gates run locally in a child bash need `export -f rg` first, else 35 of 41 fail for want of rg. Run them before the push whenever a file moved: scripts/harness-word-gate.txt names files and items.
- `Get-CimInstance Win32_Process` hangs for a minute on a loaded PC; `Get-Process` twice with a pause is enough to see who loads it.
- Stopping a worker leaves the build it started running for a while: look for cargo / rustc afterwards.
- Merging while another branch of mine waits: each merge of code to master costs the waiting branch a merge and a new CI run. Merge what needs no look first, collect the rest in one branch.

## Repo state (measured 20261228-222018)
- wt3 = this branch, HEAD f73986b14 before this handoff, 1 ahead of origin/master, 0 behind, not pushed before this handoff. Untracked docs/process/S52-agent-harness-plugins/structure.html is not ours.
- wt6 = v0.5.0/refactor/popup-behaviour, merged, clean, no longer needed. wt3 has a warm target/. Drive I: 97 GB free.
- I:/Engram (rules): the rule commit dd84c3e and 17 others are local only; push was refused, origin/master there has commits this PC lacks, and settings.json has another session's changes. Left alone; the user was told.
- A vite server of another session still runs from I:/engram-qa/wt-before on port 1431 (since 2026-12-28 04:28).

## Resume command
`git -C I:/Engram/apps/engram-dashboard-wt3 fetch -q; git -C I:/Engram/apps/engram-dashboard-wt3 log --oneline --first-parent -5 origin/master; git -C I:/Engram/apps/engram-dashboard-wt3 status -sb | head -3; git -C I:/Engram/apps/engram-dashboard-wt3 merge-base --is-ancestor v0.5.0/fix/screen-bugs origin/master && echo "S91 merged"`

## Decisions
User decided:
- (묻지 않음) 추적 항목과 리팩토링 나누기 · 상황: 추적 세션이 따로 돌고 있었음, 이 세션은 채팅 대기 줄 버그를 제안한 상태 · 선택지 없음 · 고른 것 「일단 트레킹은 저쪽에서 수정하고 있어서 섞이지 않게 하면 될것같은데? 만약에 지금 수정 가능하면 트레킹 쪽으로 넘기고 너는 리펙토링만 보면 될듯」 · 추천과 —
- `manager.rs` 나누기를 지금 시작할지 · 상황: 다른 두 브랜치의 머지 전, 겹치는 줄은 적음 · 선택지 지금 시작 ★ / 안 함 · 고른 것 「음? 나누기는 기다리고 하던지. 다른거 리펙토링 할거있나 찾아보면 될듯?」 · 추천과 갈림
- (묻지 않음) 통과한 리팩토링을 묻지 않고 머지할지 · 상황: 첫 항목 구현 중, 되돌릴 수 있음, 리뷰와 전체 CI 통과가 전제 · 선택지 머지 / 안 함 · 고른 것 「다 되면 알아서 머지하면되는데 어떤것들 작업한거지? 그리고 다른것도 탐색해주면 될것같은데?」 · 추천과 —
- 화면 동작이 바뀌는 공용화도 지금 구현할지 · 상황: 모양에 대한 대화가 끝나지 않아 바뀔 수 있음, 팝업 다섯 곳이 닫는 코드를 따로 가짐 · 선택지 구현 / 안 함 ★ · 고른 것 「아니 구현하고 이것까지 포함해서 하면될듯. esc? 이건 단축키 시스템? 에 편입시키면 되려나?」 · 추천과 갈림
- (묻지 않음) 기본 단축키를 유명 앱에 맞추기 · 상황: 흔한 동작에도 기본 키가 거의 없음 · 선택지 없음 · 고른 것 「그런것들 구글이나 마소 윈도우? 그런거 참고해서 기본 설정? 정도는 매칭시킬수 있잖아.」 · 추천과 —
- 터미널 안에서 Ctrl+W가 단어를 지울지 탭을 닫을지 · 상황: 앱 키와 셸 키가 겹침, 나중에 바꾸기 쉬움 · 선택지 터미널 안에서는 앱 키를 Ctrl+Shift로 ★ / 어디서나 Ctrl+W로 탭 닫기 · 고른 것 「어쨋든 단축키 다 등록하고, 터미널은 터미널 만의 명령? 있나? 어쨋든 무조건 관례 기준으로 단축키 구성하면 될듯.」 · 추천과 같음 · 근거: 무조건 관례 기준
- (묻지 않음) 빌드의 CPU 제한 · 상황: 여러 세션의 빌드와 테스트가 겹쳐 사용자가 PC를 쓰지 못함, 제한이 전혀 없었음 · 선택지 없음 · 고른 것 「아니다 어쨋든 빌드 때문에 끊긴다는거아냐. cpu 제한수가 있어야될듯?」 · 추천과 — · 근거: 빌드 때문에 끊김
- 세션끼리 무거운 작업을 어떻게 나눌지 · 상황: 두 세션이 동시에 빌드함, Claude가 잠금 폴더 규칙을 제안함 · 선택지 한 번에 하나만(잠금 폴더) ★ / 동시 실행 수만 제한 · 고른 것 「아니 그냥 빌드하거나 테스트할때 너무 멀티로 하지만 않으면 될듯」 · 추천과 갈림
- 한 세션에서 빌드하는 에이전트 수를 전역 규칙에 넣을지 · 상황: 워커 둘이 동시에 빌드하고 있었음, 설정으로는 막을 수 없음 · 선택지 규칙 두 줄 ★ / 안 함 · 고른 것 「ㅇㅇ 넣고」 · 추천과 같음 · 근거: 「겹치는건 서로 모르니 어쩔수 없다치고, 빌드 및 다중 에이전트 테스트? 수량 자체는 제한해야지」
- (묻지 않음) 끝나면 다음 일을 스스로 찾을지 · 상황: 첫 리팩토링 테스트 중 · 선택지 없음 · 고른 것 「ㅇㅇ 쭉쭉 진행하고, 완료하면 다음거 물색하고 물색하고 하면 될듯?」 · 추천과 —
- 앱을 띄워 확인한 뒤 머지할지 · 상황: 리뷰와 CI는 통과, 화면 동작이 바뀐 네 작업이 앱 확인만 남음 · 선택지 지금 창을 띄워 확인 ★ / 테스트 목록에 넣고 머지 · 고른 것 「그리고 내가 확인? 해야될게 너무 쌓이긴해서. 테스트 목록? 에 넣으면 될것같은데?」 · 추천과 갈림 · 근거: 확인할 것이 너무 쌓임
- (묻지 않음) 마무리 순서 · 상황: 머지 직전에 멈춘 상태, 추적 세션도 머지를 앞둠 · 선택지 없음 · 고른 것 「트레킹쪽하고 알아서 조율해서 해봐. 어쨋든 다 끝나고 핸드오프.」 · 추천과 —
Claude decided:
- A dialog that comes up by itself does not close an open popover (against the letter of ADR-0530 decision 1, recorded in ADR-0566): what was typed would be lost, and it survived before.
- jobs = 3, not 6: another session had measured 14 linkers at once taking 62 of 64 GB, and no stutter with 3.
- The popup fix of the tracking session (aae7b9d7d) was dropped for usePopup, which covers more; agreed with that session.
- No slot registry, no layout crate, no plugin seam now: the surveys found saved screens already keep unknown slot kinds.

## Stop conditions
- Launching the app window, anything that loads the PC beyond the limits, a visible change without a named outside basis: the user's word first.
- Merging: allowed for S90 items once review and the full CI run pass; what changes the screen goes to docs/unverified-tests.md. Ask once whether that also holds for the shortcuts, which are new behaviour.

## Reference paths
- docs/process/S90-shell-refactor/README.md (the queue) · docs/refactoring/shell-survey-2026-12-28/ · docs/refactoring/page-survey-2026-12-28/ · docs/research/default-shortcuts-2026-12-28.md · docs/research/terminal-focus-shortcuts-2026-12-06.md · docs/decisions/0505, 0526, 0527, 0530, 0566

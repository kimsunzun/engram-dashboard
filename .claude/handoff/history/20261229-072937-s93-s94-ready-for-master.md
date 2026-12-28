# S93 and S94 are done, reviewed and tested; they wait only for the user's yes to go to master

## What to know first
- **The merge to master is not done**: the user said 「어쨋든 쭉 하고 다 완료되면 핸드오프 하면됨」 and was asked about the merge in the closing report. One branch holds both topics: `v0.5.0/fix/small-tracking-bugs` (S94, contains S93 and master up to e7c8af98e). With a yes:
  `node scripts/integrate.mjs merge v0.5.0/fix/small-tracking-bugs --run 52395830116 --message <file>` from any worktree. Only docs were committed after the tested commit 9f2036741, so that run counts. If master has moved by more than docs, merge it in and start a new full run first.
- The refactoring session (S90) works in wt3 and changes the same focus and keymap files (ShownTabFocus.ts, LayoutLeaf.tsx, keybindings.ts). It was told about S94.
- **Precedents must be widely known products** (VS Code, Windows, Chrome, official standards); lesser known agent apps are supporting evidence only. No such precedent → ask the user; one exists → say so and go ahead.
- The user works and plays on this PC: one heavy run at a time, BelowNormal priority, --test-threads=4, VITEST_MAX_WORKERS=4. A release build takes 15 to 30 min that way.
- The files under .claude/handoff in wt2 come from several sessions; this file is the newest for this worktree.

## One-line status · next first action
- Status: nothing is half done, no worker runs, no app of ours runs.
- Next (proposal): the merge, once the user says yes. Then T-28 (a letter to a freshly started terminal agent is not submitted): measure first what sign claude gives when it takes input (costs turns of a real claude), then ask the user what happens when no sign comes. Its row in docs/tracking.md on the S94 branch has the findings.

## Repo state (measured 20261229-072902, before this handoff's commit)
- I:/Engram/apps/engram-dashboard-wt2, branch v0.5.0/fix/terminal-replay at eeb11a55c, level with its origin. No tracked changes; 168 untracked entries, old but for .claude/handoff/attachments/s93-conpty-exp.
- S94 = origin v0.5.0/fix/small-tracking-bugs at 7baad32bd, 21 commits ahead of origin/master (e7c8af98e), contains eeb11a55c. Its worktree wt5 is removed. **Read tracking.md and the S93 and S94 READMEs from that branch**, wt2's tree is older.
- Numbers: S94, T-373 and ADR-0577 were the largest seen; take new ones from all refs.
- I: has 138 GB free (wt2/target alone was 114 GB).

## Verification state
- Full CI 52395830116 at 9f2036741: passed. Before: 52381431429 at 0fa168c50 and 52364113411, passed.
- QA in the release app: S93 at 3d4803e84 PASS; S94 at 0fa168c50, everything but T-340 (8); the merge with S90 at 9f2036741 PASS. Numbers = the two READMEs.
- Reviews: TRD and code, full, one family (the user's setting), PASS.
- Not verified: a real keyboard (Korean typing and Enter in the chat box after the new rule for held keys: docs/unverified-tests.md has a row for it) · a phone · a real e-ink screen · the real OS folder dialog · more than 60 s of endless output.
- Re-run: `node scripts/integrate.mjs start` on the pushed branch.

## Failed approaches (do not)
- The newer conpty.dll that VS Code ships, instead of a replay in parts: still damages lines and its questions to the terminal are answered again by a replay, into the shell's input line (ADR-0567).
- Recording a size after the console was told: the redraw can stand in front of it.
- `oncePerPress` on chat.send: a Korean IME may send Enter a second time as a repeat, then the message would stay. Taken off again.
- Clearing the ⊘ of a refused start in the page alone: the daemon records a refusal as last_failure, so it stays (T-340 (8)).
- `mutate.mjs` in wt2: refuses because of old records under .claude/handoff ("marker scan before mutation: found"); use a detached copy of the commit. For ACP tests of the agent crate build `cargo build -p engram-dashboard-agent --bin engram-fake-acp --features test-support` in the copy first.
- `build-release.ps1` with leftover packages in node_modules: "some production dependencies ... are not in the notice: tslib@2.8.1"; `npm install --ignore-scripts` removed them.

## Resume command
- `git -C I:/Engram/apps/engram-dashboard-wt2 fetch -q; git -C I:/Engram/apps/engram-dashboard-wt2 log --oneline --first-parent -5 origin/master; git -C I:/Engram/apps/engram-dashboard-wt2 log --oneline -5 origin/v0.5.0/fix/small-tracking-bugs; gh run list --branch master -L 2`

## Decisions
User:
- (묻지 않음) 사례가 있고 없을 때의 진행 방식 · 상황: 남은 버그와 UI 항목 목록을 냄 · 선택지 없음 · 고른 것 「일단 버그든 뭐든 사례 없으면 나에게 물어보고 아니면 얘기하고 진행하면됨.」 · 추천과 —
- 데몬 재시작 뒤 에이전트를 자동으로 다시 켤지 (T-289) · 상황: 2026-12-28에 물은 뒤 답 대기 중 · 선택지 켬 ★ / 안 함 · 고른 것 「데몬 재시작했을 에이전트 자동 키는건 대기하고」 · 추천과 갈림
- 끝없는 출력 메모리 측정을 테스트 앱에서 할지 (T-347) · 상황: 약 2분 부하 · 선택지 함 / 안 함 · 고른 것 「테스트앱에서 측정은 해도ㅜ되고」 · 추천과 —
- 출력 일시정지 기준값을 다시 잴지 (T-349 (1)) · 상황: 지난번 19분 뒤 중단됨 · 선택지 함 / 안 함 · 고른 것 「출력 일시정지? 그것도하고.」 · 추천과 —
- (묻지 않음) 근거로 쓰는 사례의 기준 · 상황: 조사 보고서가 덜 알려진 에이전트 앱을 주 근거로 씀 · 선택지 없음 · 고른 것 「사례도 어디 구석탱이가 아니라 범용사례여야됨.」 · 추천과 —
- V8 컴파일 캐시를 끄는 브라우저 옵션을 앱에 넣을지 (T-347) · 상황: 60초 출력에 519MB가 157MB로 줄어듦, Microsoft는 배포 앱에 플래그를 권하지 않음, 되돌리기 쉬움 · 선택지 적용 ★ / 안 함 · 고른 것 「ㅇㅇ 알아서하고, 윈도우 전용인가?」 · 추천과 같음 · 근거(Claude): 이미 다른 플래그 2개를 쓰고 있음
- (묻지 않음) CI가 자주 실패하는 원인 · 상황: 최근 완료된 403회 중 82회 실패 · 선택지 없음 · 고른 것 「CI 은근히 자주 실패하는데 뭣때문인지 이왕이면 확인해」, 「실패원인보고 그냥 정상적인 실패면 놔두고, 아니면 테스트 코드에서 문제있는 실패?는 수정하고.」 · 추천과 —
- (묻지 않음) 어디까지 하고 끝낼지 · 상황: 메모리 옵션을 답하면서 말함 · 선택지 없음 · 고른 것 「어쨋든 쭉 하고 다 완료되면 핸드오프 하면됨.」 · 추천과 —

Claude:
- ADR-0567 (a replay in parts; not a screen model in the daemon, which is what VS Code does today, and not the newer conpty.dll), ADR-0570 (the browser flag), ADR-0575 (a usage report with a cost ends an agent's own work), ADR-0577 (the focus after a pick). Grounds and rejected alternatives stand there.
- The marks of the output pause stay: they lie between VS Code's and xterm.js's figures; a viewer on the same PC never built up a backlog, so nothing could be compared.
- CI: 52 of the 82 failed runs were real, 29 a flaky test, 1 a download. Fixed the tests that were the problem (S94 README, item 10; T-362). Not done, each needs a decision: one line-ending rule for files that tests read (would have saved 10 runs), a record of flaky first attempts, nextest with a flaky report.

Open (ask one at a time):
1. The merge of S93 and S94 (above).
2. **T-340 (8):** after a preset is repaired the ⊘ of its refused start stays. The user decided on 2026-11-06 that a failed create is marked (ADR-0348). Recommended: do not record a refusal the roster summary shows by itself; JetBrains checks such marks again by itself.
3. T-340 (4): faded nodes of the reference graph in e-ink; no widely known graph tool with a rule was found.
4. T-28, after the measurement. 5. T-349 (2), T-289 (waiting by the user's word).

## Left on this PC
- A session file of the QA with a real claude: ~/.claude/projects/C--Users-kimsunzun-AppData-Local-Temp-claude-s-340190345628-scratchpad-t347-qa94-chat, beside those named in the handoff before. Deleting them is the user's.
- The console experiment's scripts and table: .claude/handoff/attachments/s93-conpty-exp (untracked; the recordings are deleted, host.py makes new ones).

## Reference paths (on origin/v0.5.0/fix/small-tracking-bugs)
- docs/process/S94-small-tracking-bugs/README.md · docs/process/S93-terminal-replay/README.md · docs/tracking.md rows T-28, T-340, T-358, T-373

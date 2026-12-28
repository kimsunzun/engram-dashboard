# S89 and S91 are on master (T-341, T-342, T-320, T-348 and small screen bugs) - nothing is half done; next is T-358, or the user's answer to one of two questions

## What to know first
- This session holds the **tracking side** (bugs of docs/tracking.md); refactoring (S90, default shortcuts) is another session, worktrees wt3 and wt6. User: 「리펙토링 세션에서는 리펙토링만 하고 여기는 트레킹만 건들면 될듯?」. That session has handed off too.
- **The user works and plays on this PC.** On 2026-12-28 our parallel builds made a game test impossible. One heavy run at a time per session, VITEST_MAX_WORKERS=4, RUST_TEST_THREADS=4, BelowNormal priority; cargo's jobs limit stands in ~/.cargo/config.toml. Automated tests: prefer the full CI run on GitHub over a local one, and let QA reuse its result.
- The working way the user set: do what needs no decision, research other products before raising a decision, raise one question at a time.
- The files under .claude/handoff in wt2 come from several sessions; this file is the newest for this worktree.

## One-line status · next first action
- Status: everything of S89 and S91 is merged (bf2274917), reviewed, QA passed. No worker is running.
- Next (proposal): **T-358** - a terminal whose rows grew loses about 80 of 120 lines on a page reload or when the agent is opened in another slot, as before S91. Cure as in VS Code: record size changes with the output and replay them. It needs a TRD (ring in agent output_core, protocol, TerminalSlot.tsx). Tell the S90 session before touching TerminalSlot.tsx: it wants copy and paste keys there.
- Then the ones without a decision: T-338 (1) (a rename question shows the old name, daemon link/peer/approvals.rs; fix described in the row's scouting: refresh the pending question in sync_state), T-356, T-355, T-362, T-28, T-318.

## Repo state (measured 20261228-223308, before this handoff's commit)
- I:/Engram/apps/engram-dashboard-wt2, branch v0.5.0/fix/tracking-bugs at 5281a03fd, level with its origin, contained in master. No tracked changes; 167 old untracked files.
- origin/master = bf2274917 (merge of v0.5.0/fix/screen-bugs, which contains S89). The worktree wt5 of S91 is removed; its branch stays.
- Cut a new branch from origin/master for new work. Numbers: S90 is the refactoring session's; take S<n> and T-<n> from all refs (T-363 and ADR-0566 were the largest seen).
- I: has 268 GB free.

## Verification state
- Full CI 52303843233 at 27fa96104: passed. Master's own run 52305542627 after the merge: in_progress when this was written.
- QA in the app at 1a569e57a (debug and release, real console, 120 lines compared one by one): PASS. Numbers = docs/process/S91-screen-bugs/README.md and T-358.
- After S90's popup work was merged in: type check, 3,746 page tests, full CI. **Not looked at in the app after that merge:** the agent tree's menus together with the new popup behaviour.
- Not verified: dragging the real window edge (the PC was locked; the divider was used) · the phone beyond unit tests · light and e-ink · the numbers on Windows 10.
- Re-run: `node scripts/integrate.mjs start` on a pushed branch; locally `VITEST_MAX_WORKERS=4 npx vitest run src/components/slot src/components/agent`.

## Failed approaches (do not)
- xterm's `windowsPty` without changing both sizes in one step: lines are doubled. A `fit()` beside the one step in TerminalSlot.tsx brings the lost lines back (ADR-0564).
- `terminal.reset()` at the start of a replay: old output still waiting is drawn into the cleared screen; inside a write callback it leaves the parser in the middle of a sequence. It is written as ESC c now.
- `truncated` of the subscribe answer as the sign of a lost head: the daemon never sets it for the page.
- Moving pulled lines out again after the columns grew: worked in the measurement, but writes into the terminal behind the program's back; not tried with full-screen programs.

## Resume command
- `git -C I:/Engram/apps/engram-dashboard-wt2 fetch -q; git -C I:/Engram/apps/engram-dashboard-wt2 log --oneline --first-parent -5 origin/master; gh run list --branch master -L 2`

## Decisions
User:
- (묻지 않음) 어디까지 알아서 고칠지 · 상황: 버그 5건과 순서를 제안함 · 선택지 없음 · 고른 것 「음? 확인해보고, 쭉 진행하면 되긴하는데 … 어쨋든 명확한것들은 너가 알아서 수정 진행하면 될듯」 · 추천과 —
- (묻지 않음) 트래킹과 리팩토링 세션의 분담 · 상황: 두 세션이 같은 저장소에서 따로 작업 중 · 선택지 없음 · 고른 것 「음? 리펙토링 세션에서는 리펙토링만 하고 여기는 트레킹만 건들면 될듯?」 · 추천과 —
- 하던 것 다음에 T-28과 T-318을 이어서 할지 · 상황: 버그 5건 작업 중, Claude가 다음 순서로 냄 · 선택지 이어서 함 ★ / 안 함 · 고른 것 「그럼 일단 구지 무리해서 하지말고 하던거나 마저 마무리 하면 될듯.」 · 추천과 갈림
- S75 머지로 풀린 T-348을 이번에 할지 · 상황: 앞서 하던 것만 마무리하기로 함, 충돌 이유가 사라짐 · 선택지 지금 함 / 기록만 ★ · 고른 것 「음? 할거 있으면 해.」 · 추천과 갈림
- (묻지 않음) 결정이 필요한 것을 다루는 방식 · 상황: 화면 버그 9건을 조사함, 일부는 선택이 필요 · 선택지 없음 · 고른 것 「쭉쭉 해. 뭔가 결정이 필요없는건 너가하고 결정이 있는건 외부 사례 조사한다음에 올리면 될듯?」 · 추천과 —
- S89와 S91을 master에 머지할지 · 상황: 리뷰와 QA와 전체 CI 통과, 리팩토링 세션이 먼저 머지하기로 함 · 선택지 머지 ★ / 안 함 · 고른 것 「리펙토링이 머지하고 너가 머지하면 어쨋든 대충 한차례 정리되는거지? 다 되면 핸드오프 하면 될듯.」 · 추천과 같음 · 근거(Claude): 검증이 끝났고 CI를 막던 T-320 수정이 들어 있음
- (지적) 「음? T-302 다른곳에서 수정 안하고 있었나?」 → T-302 추천을 취소하고, 그 뒤로 추천 전에 머지 안 된 브랜치도 확인함

Claude:
- ADR-0564 (a replay is drawn at the console's size, one size step), ADR-0565 (a loaded history ends with one turn end, no wait row while it loads). Grounds and rejected alternatives stand there.
- The terminal follows a drag only after 50 ms of rest; ground: Superset waits 75 ms, ADR-0562. Reported to the user, no objection.
- T-286 (1) was dropped from S91 and went to S90's popup work.
- **Decided by precedent and told to the user, not built** (docs/research/open-ui-choices-other-products-2026-12-28.md): focus goes back to the slot last used when its tab is shown again, and into the slot just filled from the monitoring picker (7, 9; T-273) · a new agent's row shows the existing "Starting" sign until its start is confirmed (5; T-338 (2)) · a launch-block mark goes once a re-check passes, the mark of a failed start stays (6; T-340 (8)) · an error icon in front of a field's error line (3; T-340 (6)) · in e-ink a plate with a border instead of the see-through cover (4; T-340 (4)) · a slow phone is not cut (10; T-349 (2)). Faded graph nodes stay: no precedent found.

Open (ask one at a time):
1. **Agents after a daemon restart (T-289):** asked 2026-12-28, not answered. Recommended: reopen only those that were running, send no message, a switch in Settings that is on. It reverses the user's decision of 2026-07-09 and needs T-57 fixed first. T3 Code and Herdr have it on, Paseo off.
2. **T-347, page memory under endless output:** may a run of 2 min with artificial output go in a test app? Asked twice, not answered. It compares the heap with and without `--js-flags=--no-compilation-cache`.
3. T-349 (1), the marks of the output pause: the 30 s measurement was allowed (「부하 측정? 이거 빨리되는거면 지금 하던지.」) but had not finished after 19 min beside other work and was cut off. It is not quick: ask again before a new try.

## Left on this PC
- Session files of QA under ~/.claude/projects: I--engram-qa-engram-qa-20261228-124339-work-a and -work-c, I--engram-qa-engram-qa-20261228-163741-work, one ...-Temp-engram-cli-c2-live-* and six ...-Temp-engram-kits-claude-*. Deleting them is the user's.

## Reference paths
- docs/process/S91-screen-bugs/trd-resize.md (§1 numbers, §4 what is left) · docs/decisions/0564-*.md · docs/decisions/0565-*.md · docs/research/open-ui-choices-other-products-2026-12-28.md - all on master, not in this branch's tree

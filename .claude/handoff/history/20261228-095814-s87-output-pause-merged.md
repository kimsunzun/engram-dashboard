# S87 (T-80) is done and merged: a terminal that outruns the app is paused, the link stays - nothing left to build, two questions open

## What to know first
- S87 is on master (bddc5519b). Nothing of it is running or uncommitted. A next session starts something new, or takes up the user's answer to one of the two questions below.
- The user is learning this topic: explain with short sentences, one thing at a time.

## One-line status · next first action
- Status: agent, platform, daemon and transport parts built, reviewed (deep, both families), QA run, full CI passed, merged and pushed.
- Next: ask the user the first open question (below), one at a time. No other step of this topic is waiting.

## Repo state (measured 20261228-094919, before this handoff's commit)
- I:/Engram/apps/engram-dashboard-wt2, branch v0.5.0/fix/output-pause at 8b954b885, level with its origin; the merge commit bddc5519b is the one commit it is behind origin/master. No tracked changes. Untracked: 167 old handoff attachments and explain pages of earlier sessions.
- Commits: 993fb6f38 (unit 1: agent, platform) · ef68f1a38 (ADR link) · 5268e1636 (unit 2: daemon, transport) · 238348a51 (qa binding) · 8b954b885 (docs).
- I: has 95 GB free; this worktree's target/ is 108 GB.
- Other branches: S75 (mobile-client-daemon) edits `conn_port.rs`, `link/` and transport `peer.rs`. When it merges master: `FrameSink::try_send_counted` is required now (every sink with a queue must keep the permit with its item), and `next_turn` in peer.rs has a new parameter and a new `Turn::Inbound`.

## Verification state
- Full CI 52191281050 at 238348a51: passed. Master's own run 52197550437 after the merge: in_progress.
- QA at f66bbf0ae: affected set (platform 276, agent 1,725, transport 407 / 518, daemon 1,485, frontend 5,641), both token lanes, mutation check 2 of 2: passed. One known failure: `ignored_daemon_kill_cleans_pty_child`. Re-run = `node scripts/affected-tests.mjs --base 93a73087b` and the lines it prints.
- Release builds side by side, 60 s of endless output in a shown slot: 4 and 16 link drops without S87, 0 in four runs with it. A command behind 45,240 queued frames: 2.5 - 4.5 s before the transport fix, 11 - 19 ms after (debug).
- **Not shown in the live app: the pause itself** - the page kept up, so only the automated tests prove it.
- Not verified: the marks (trial values) · dragging a real window edge during the output (row in docs/unverified-tests.md) · macOS: one of the new tests is red there (T-345) · whether S87 costs throughput (one baseline run was 9% faster, PC load differed).

## Failed approaches (do not)
- Closing the pseudo console while a descendant keeps writing: the close did not return in 21 of 41 runs after a pause. The rest of the group is ended first now (ADR-0562 decision 7).
- Writing the whole outgoing queue in one turn: commands wait for all of it and a slow but steady viewer is cut as idle.
- Bounding the turn alone was not enough: silence has to be judged after the frames already read were let in.

## Resume command
- `git -C I:/Engram/apps/engram-dashboard-wt2 fetch -q; git -C I:/Engram/apps/engram-dashboard-wt2 log --oneline -5 origin/master; gh run list --branch master -L 2`

## Decisions
User:
- 설계가 끝난 S87 구현을 시작할지 · 상황: TRD 리뷰 통과, 구현 순서를 보여 줌 · 선택지 시작 ★ / 안 함 · 고른 것 「ㅇㅇ 구현 쭉 다해. 뭐뭐 구현하는거였지?」 · 추천과 같음 · 근거(Claude): 이미 승인된 설계이고 막힌 것이 없음
- (묻지 않음) 이 세션에서 어디까지 할지 · 상황: 1단계 코딩 중 · 선택지 없음 · 고른 것 「어쨋든 다 작업하고 핸드오프 남기면 될듯.」 · 추천과 —
- (묻지 않음) S87을 master에 머지할지 · 상황: 1단계 코딩 중, Claude는 머지하지 않고 핸드오프에 승인 대기로 남기겠다고 했음, 전체 CI 통과가 머지 조건 · 선택지 머지 / 승인 대기로 남김 ★ · 고른 것 「머지는 알아서 하고 쭉 진행해.」 · 추천과 갈림

Claude:
- On Windows the rest of the agent's process group is ended before the terminal is closed at a natural exit. Ground: the Job ended the same processes moments later anyway. Cost: they no longer get the console's close event first. Reported to the user, no objection so far.
- The transport is changed after all (32 frames per outgoing turn), because the bigger queue made its unbounded turn harmful. TRD §4 had left this open.
- A resize can wait on a paused terminal after 683 of them in one pause: accepted, written in ADR-0562.
- Merged although the page's memory grows without a bound seen (stop condition of the TRD): the same without S87, reported to the user, nothing added for it.

Open (one at a time):
1. May the 30 s load measurement of the marks run? Asked on 2026-12-28, not answered. Command in T-349.
2. Should a viewer that is slow but keeps reading be cut after some time? As built: no limit. Matters once phones attach (T-349).

Found on the way, not started: T-345 (macOS loses the last output) · T-346 (probe red on unix since 2026-12-10) · T-347 (page memory grows 20 - 25 MB/s under endless output) · T-348 (old lines overwritten after a resize).

Left on this PC by the token lanes: two codex conversations in ~/.codex (01a2b9ef-1bfa-71d1-84f1-fa4c0a5be720, 01a2b9ef-46cb-7e73-b964-d3ce1bb8789c) and seven claude session files under ~/.claude/projects (folders ...-Temp-engram-kits-claude-*, ...-Temp-engram-cli-c2-live-*); deleting them is the user's.

## Reference paths
- `docs/decisions/0562-*.md` · `docs/tracking.md` T-345 to T-349 · agent `src/output_pause.rs` header · daemon `src/output_backlog.rs` header · transport `src/peer.rs` `next_turn`

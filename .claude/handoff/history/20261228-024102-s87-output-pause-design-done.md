# S87 (T-80): design reviewed, nothing built - next is coding the pause of a terminal that outruns the app

## What to know first
- The user wants the build started in a fresh session, and gave the go-ahead: 「문제없으면 진행해. 쭉쭉」, 「알아서 진행하고」, 「알아서혀」. No further question is needed before coding.
- They are learning this topic: explain with a picture, short sentences, one thing at a time; they stop long or abstract answers. Their page = `docs/process/S87-output-pause/spec-brief.html` (Korean).
- S78 (tracking sweep, about 30 rows) is merged: db59c7ea on master, full CI 52116582009 passed. Nothing of it is open.
- Merging S87 to master was not asked for yet. For S78 the user first excluded the merge, then said 「ㅇㅇ 알아서 하고」 when asked.

## One-line status · next first action
- Status: branch claimed, survey, TRD (reviewed PASS), ADR-0562 and the user's page are committed and pushed. No code changed.
- Next: `/engram-implement` from the plan notice (§1) with `docs/process/S87-output-pause/trd.md`. Merge origin/master first (2 commits, tests and tracking only when measured). Unit 1 = agent crate (gate, pump wait, stop, natural exit), then unit 2 = daemon (permit from `FrameSink` to `RawOut`, counting sink, queue size, real-socket tests, `ws_e2e` case09). Sequential, one coder each. Risk area (lifetime, kill): review `deep`.
- Before unit 2 read S84 (`docs/process/S84-*/README.md`): the shell now sends output to the page in batches. It is in the base; the TRD was written without looking at it. It touches the hop after ours (TRD §8, webview backlog), not the daemon - 미검 추정.

## Repo state (measured 20261228-024016, before this handoff's commit)
- I:/Engram/apps/engram-dashboard-wt2, branch v0.5.0/fix/output-pause at 03ab2e204, level with its origin, base 7a9e32622, 2 behind origin/master (1fce82385). No tracked changes. Untracked: 167 old handoff attachments and explain pages of earlier sessions.
- I: had 63 GB free on 2026-12-27 12:08; a cold build of the whole workspace takes about 40 GB.
- Other branches near this code: v0.5.0/feat/mobile-client-daemon (S75) edits `link/` and `conn_port.rs`; v0.5.0/feat/chrome-ui (S79) edits the UI. Keep the change in `conn_port.rs` to one additive piece.

## Verification state
- TRD review: full, Claude lead (FIX: 2 must, 8 recommended) + GPT cross-family (FIX: 3 must); draft 2 re-reviewed by the lead: PASS with 4 recommended. Those 4 are worked into the TRD and were **not** re-reviewed: the gate as a map of last steps, natural exit opening the gate only where `CLOSE_NEEDS_DRAIN`, the turn logic of a deep queue, the memory figures.
- `adr.mjs lint` clean, index check without differences.
- Verified in code by main: the queue item lives until its write ends (`peer.rs` `on_cmd`, `PeerOp::Notify`); the write deadline is 19.999 s. Superset's fix and its removed acks were read in its issues (#5747, #5031, #7145).
- Unverified: every number of the marks (trial values, TRD §7 names the measurement) · 16 shown agents as the size · whether the backlog moves into the webview · whether claude writes synchronously.
- Master's own CI fails now and then on tests that need fixing on their own, none from this topic: `peer_mail_tests` a_bare_name_on_two_pcs… (run 52144636101), `buildOutputCargo` 5 s (raised to 60 s by S86), T-320, T-335. The user asked why the failure mails come; answered.

## Failed approaches (do not)
- No acknowledgement from the screen: Superset removed it, lost acks stopped agents for good.
- No set of "behind" subscriptions in the gate: a "free" that overtakes a "behind" leaves the agent paused. Keep the last step per subscription.
- Do not look at the subscribers list from inside the gate: the replay is sent under that lock (deadlock, also of the kill).
- Dropping `self.reader` does not unblock ClosePseudoConsole; it has to be read (T-79, `drain_unread`).
- QA in this worktree: `mutate.mjs` refuses because two old result files under `.claude/handoff/attachments/s55-u3u4-2026-12-06/` hold its marker. Run mutations in `git worktree add --detach` of the commit.

## Resume command
- `git -C I:/Engram/apps/engram-dashboard-wt2 fetch -q; git -C I:/Engram/apps/engram-dashboard-wt2 status -sb | head -1; git -C I:/Engram/apps/engram-dashboard-wt2 log --oneline HEAD..origin/master | head`

## Decisions
User:
- (묻지 않음) 출력이 넘칠 때 연결을 끊을지 에이전트를 멈출지 · 상황: 터미널 하나가 쏟아내면 모든 에이전트 화면이 함께 끊김, 되돌릴 수 있음 · 선택지 멈춤 ★ / 끊음 · 고른 것 「딱히 뭐 큰 수정없는거지? 그 방식으로 하고」 · 추천과 같음 · 근거: 「일단 보통 끊는 방식은 안한다는거잖아. 보통 국룰은 뭐임?」
- 줄인 범위로 만들지(막고 풀기, 받을 곳이 없으면 풀기, 막힌 중에도 중지) · 상황: 화면이 그렸다고 알려 주기와 채팅은 뺌, 앱이 멎은 경우는 이미 있는 20초 장치가 끊음 · 선택지 진행 ★ / 안 함 · 고른 것 「한번 html로 구조도로 그려주고 진행은 음.. 문제없으면 진행해. 쭉쭉」 · 추천과 같음 · 근거(Claude): 같은 구조인 Superset이 80줄쯤으로 고침
- (묻지 않음) 다른 곳의 구현을 먼저 볼지 · 상황: 할 일이 여섯 가지로 보여 범위가 커 보임 · 선택지 없음 · 고른 것 「야 뭔가 내용이 많아보이는데 다른곳은 어떤식으로 구현했는지 오픈소스 여러개 참고해봐.」 · 추천과 —
- (지적) 「일단 3번은 지금 하고있는거 아님?」 → 오래 막히면 끊는 장치를 새로 만들지 않고 이미 있는 쓰기 제한 시간을 씀
- (지적) 「구조도 그림은 잘 그렸는데 읽는 스레드가 뭐고, 약간 디테일이 필요할것같은데」 → 페이지에 에이전트 하나를 확대한 그림과 단계 표를 넣음
- S78 트래킹 수정을 master에 머지할지 · 상황: CI 통과, 충돌 없음, 전날 밤에는 「머지 빼고 다 하면 될듯」으로 정했음 · 선택지 머지 ★ / 안 함 · 고른 것 「ㅇㅇ 알아서 하고」 · 추천과 같음 · 근거(Claude): 늦어질수록 충돌이 늘어남
- (묻지 않음) 구현을 이 세션에서 이을지 · 상황: 맥락이 60%를 넘음, 설계 리뷰가 도는 중 · 선택지 설계를 확정한 뒤 핸드오프 ★ / 이어서 구현 · 고른 것 「핸드오프? 하고 나서 시작하는게 좋지 않음? 작업 시작할때는?」 · 추천과 같음

Claude:
- Terminal agents only; chat keeps its path (little output, other reading structure). Shown to the user, not objected to.
- The queue grows to 82,480 frames instead of sending replays in pieces, because four ordinary cases overflow 4,608 (TRD §4).
- Marks 500,000 / 100,000 bytes and 1,024 / 256 frames as trial values.

Open (ask at the close, one at a time): should a viewer that is slow but keeps reading be cut after a total pause (default: no; Superset 30 s, tmux control mode 5 min; matters for phones) · T-319, edits of the qa binding that need approval · the GPT must left unbuilt in S78 (a Fresh launch releases the stored handle before it is published, ADR-0226 decision 1).

## Stop conditions
- The live test shows the webview growing without bound or Ctrl+C lagging by seconds: report it before adding anything (TRD §8).

## Reference paths
- `docs/process/S87-output-pause/trd.md` · `docs/decisions/0562-*.md` · `docs/research/terminal-output-backpressure-2026-12-27.md` · agent `src/transport/pty.rs` (`run_pump`, `PtyTransport::shutdown`, the exit watcher) · daemon `src/agent_conn.rs` `FrameOutputSink`, `link/server.rs`, `link/wire.rs` `RawOut`, `connection_core/subscribe.rs`

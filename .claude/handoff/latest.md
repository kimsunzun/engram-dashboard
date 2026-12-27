# Code clean-up and load topics (S76 - S83) are merged; terminal output batching (S84) waits for a look at how other apps do it, then split two more files

## Know first
- The user asked for the hand-over and for the next session to go on with the work: 「ㅇㅇ 핸드오프? 할 수 있으면 핸드오프 하고 그 다음 세션에서 그것까지 작업 진행하면 될듯?」 - "that" = splitting `service.rs` and `ops.rs` too. After the load report, start when they say go.
- Finish talking before starting work: 「뭔소리야 아직 얘기 다 안끝냈는데 일은 왜 진행해」. Do the obvious without asking, ask only what needs them: 「ㅇㅇ 뻔한건 넣어. 물어볼건 물어보고.」
- Explain by what happens on screen; the user did not know the terms "batching", "streaming redraw". Reply in Korean, short, answer first.
- The logged-in account changed on 2026-12-27 (now nm-fc.com); the user said to go on with it. Git still commits as kimsunzun@naver.com.
- Branches cut before 2026-12-27 (S75 mobile, S78, S79) conflict in the five split files: `docs/process/S82-split-large-files/merging-older-branches.md`.

## One-line status · next first action
Everything agreed is on master except S84. Next first action (proposal): one research worker on how other terminals batch output (below), then a one-screen answer to the user; meanwhile the split of `crates/engram-dashboard-asset-library/src/ops.rs`.

## What is on master (cd5a5086b)
| Topic | Result |
|---|---|
| S76, S81, S83 chat | key to paint at 300 turns 1,062 -> 31 ms (S76), main thread per key 28.6 -> 11.4 ms (S83), per streamed delta 1,082 -> about 35 ms over the three; headless Edge. In the app only S83 was timed, at 100 turns: key 16.5 -> 8.6 ms, delta 36.8 -> 23.0 ms |
| S77 | refocusing a focused slot sends nothing; profiles saved only on a change (ADR-0291 amendment); replay shares the ring |
| S80 | unused code removed, duplicates merged |
| S82 | asset-library `lib.rs`, agent `commands.rs`, shell `layout/apply.rs` and `layout/commands.rs`, daemon `connection_core.rs` split |
Tracking added: T-330 (monitoring picker cannot scroll), T-331 (PowerShell 7 agents take about 25 s to end and hold other input).

## Work left, in order
1. **Terminal output batching, S84** - branch `v0.5.0/fix/output-batching`, worktree wt6, 3531cc153, pushed. Built and reviewed, not merged, no QA.
   - What it does: frames that come within 5 ms of one that left go to the page as one message under 1,024 bytes, and always before the next event. It covers every terminal slot of the app (claude and codex terminal mode, cmd, PowerShell), not terminals outside it.
   - The user wants to see how others do it before deciding: 「이건 다른곳은 어떻게 쓰고있나 봐야될것같은데?」. Not started. Look at source, with links: VS Code (ADR-0046 cites a 5 ms buffer - verify), Hyper, Tabby, WezTerm, Windows Terminal, xterm.js write buffer and flow control, Tauri terminals, agent-management desktop apps. Then `docs/research/` report, and recommend merge or drop.
   - Main told the user it would be dropped if the 76 s prints were not explained. They are explained (next section), so the choice is open again.
   - If it goes in: fill ADR-0560 (scaffold on that branch; text = decisions and rejected list of `trd.md`), settle the 31 ms trickle question, merge master, QA with GUI (rows in `trd.md` section 4, first of all: a program that prints a block and exits at once still shows its last line; echo in one terminal while another prints), full CI, merge. If it is dropped: say so in the S84 README, close ADR-0560 as rejected or remove the scaffold commit, keep the branch.
2. **Split two more files** (user: 「ㅇㅇ 나눌 수 있으면 나누는게 맞지.」), one branch each, new S number (take it by `docs/workflow/branch-commit.md` after a fetch; S84 is the last one known here). This branch, `v0.5.0/refactor/split-more-files`, is empty but for this handoff: use it for the first.
   - `crates/engram-dashboard-asset-library/src/ops.rs` (13,381 lines at 234fadbb, 4,266 production): no plan yet, looks like the five done.
   - `crates/engram-dashboard-messaging/src/service.rs` (13,795 lines, 3,037 production): `send_pipeline` is one function of 460 lines; decide file split only, or the function too. The survey put it under "needs a design decision first".
   - No other open branch changed either file on 2026-12-27.
   - Way of working that held: a coder with a brief like `split-brief-example.md`, a script that proves the move, planted violations for every source scan, one light review, full CI, merge. What reviews found each time: a rule or ADR anchor left in another file than its code, comments naming the old file.

## Verification state
- Run on every merged topic: its suites, review, full CI green before the merge. Re-run of anything: `node scripts/affected-tests.mjs`.
- S84, run: shell and page suites, 17 undo checks, deep review (Claude PASS; codex 3 findings, a checker judged none needs a fix). Medians of two series: CPU -50 % at 173 columns, -57 % at 40; messages 15 % and 8 %; echo the same.
- S84, the 76 s prints: not the new code (high confidence). Daemon and page stamps differ by 1 - 3 ms; the old build has prints of 62.7 s too, and so has output no window shows; they come with the PC at about 100 %.
- S84, not settled: one line every 31 ms cost 23 % more webview and gpu CPU in the new build in five uneven rounds, no mechanism found. Re-run on a quiet PC: `trickle3.sh` needs the two builds in the scratchpad (`coder84/old`, `coder84/new`); if they are gone, build both again.
- Not verified: the feel of typing in a real long chat; a real Korean IME (row in `docs/unverified-tests.md`).

## Failed approaches (do-not)
- Picking the page of a running app by its url in a CDP script: the pre-warmed spare window lists first and shows `about:blank`. Pick the page whose Tauri label is `main` (`measure4.mjs`).
- Nagle off: no effect. Detaching Kill: a usual kill is under 60 ms.
- Batches over 1,024 bytes, or a timer in `output_channel.rs`: the last lines of an ending agent get lost (`trd.md`, Rejected).
- Reading local full test runs under load as a verdict: `src/util/buildOutputCargo.test.ts` times out (T-308), once in CI too; re-run the failed job once.

## Repo state (measured 20261227-214933)
- wt3 = this branch, cut from origin/master cd5a5086b, only this handoff on top. Untracked `docs/process/S52-agent-harness-plugins/structure.html` is not ours: leave it.
- wt6 = S84, clean, 7 commits ahead of and 0 behind origin/master. No worker runs. wt5 and wt7 were removed.
- Drive I: had about 220 GB free; five or more worktrees with a full `target` fill it. Delete `target` when a topic is merged.

## Resume command
`git -C I:/Engram/apps/engram-dashboard-wt3 fetch -q; git -C I:/Engram/apps/engram-dashboard-wt3 log --oneline --first-parent -5 origin/master; git -C I:/Engram/apps/engram-dashboard-wt6 status -sb | head -3`

## Decisions
User decided:
- 세션 ID가 덮일 수 있는 버그를 고칠지 · 상황: pid가 우연히 겹쳐야 생김, 재현 못 함 · 선택지 고침 ★ / 안 함 · 고른 것 「우연히 같은 pid? 뭔가 나올것같지 않은 버그는 넘겨」 · 추천과 갈림 · 근거: 나올 것 같지 않은 버그
- (묻지 않음) 이미 선택된 슬롯 재클릭 · 상황: 클릭마다 모든 창에 레이아웃을 다시 보냄, 작은 수정 · 선택지 고침 ★ / 안 함 · 고른 것 「그건 그냥 하면되는거잖아.」 · 추천과 같음 · 근거(Claude): 쓸데없는 일을 없앰
- 묻는 기준 · 상황: 항목마다 하나씩 묻고 있었음 · 선택지 없음 · 고른 것 「ㅇㅇ 뻔한건 넣어. 물어볼건 물어보고.」 · 추천과 —
- 프런트엔드 나누기(T-148)를 이번에 넣을지 · 상황: 기준이 없어 8월부터 보류 · 선택지 넣음 / 안 함 ★ · 고른 것 「어쨋든 그건 빼고 진행하면 될듯.」 · 추천과 같음 · 근거(Claude): 어떤 기준으로 나눌지부터 정해야 함
- (묻지 않음) 밤사이 머지 · 상황: 머지는 승인받는 규칙이 있음, 전체 CI 통과 뒤에만 머지 · 선택지 없음 · 고른 것 「머징도 하고」 · 추천과 —
- (묻지 않음) 부하가 큰 곳을 더 찾아 고치는 일 · 상황: 처음에는 점검만 하려 했음 · 선택지 고침 / 점검만 · 고른 것 「그냥 너가 판단했을때 부하 부분이 커서 명확하면 알아서 수정해.」 · 추천과 — · 조건: 「부하 부분이 커서 명확하면」
- 모바일 세션과 겹쳐도 큰 파일을 나눌지 · 상황: connection_core.rs를 모바일 브랜치가 고치는 중 · 선택지 나눔 ★ / 기다림 · 고른 것 「결국 다 해야되는거니 진행은 하고.」 · 추천과 같음 · 근거: 결국 다 해야 함
- (묻지 않음) 터미널 출력 묶기 · 상황: 만들어 둔 것을 머지할지 전 · 선택지 없음 · 고른 것 「이건 다른곳은 어떻게 쓰고있나 봐야될것같은데?」 · 추천과 —
- (묻지 않음) 남은 큰 파일 나누기 · 상황: service.rs와 ops.rs를 안 나눴음 · 선택지 나눔 / 안 함 · 고른 것 「ㅇㅇ 나눌 수 있으면 나누는게 맞지.」 · 추천과 —
- (지적) 「뭔소리야 아직 얘기 다 안끝냈는데 일은 왜 진행해」 → 시작한 작업 두 개를 멈추고 얘기를 끝낸 뒤 시작함
Claude decided:
- S84 is not merged before its slow prints are explained - a pass on medians hid them.
- Fix thresholds were set before measuring (kill 100 ms, S84 -40 % CPU) and not moved afterwards.
- `content-visibility` per turn (chat, saves a further 10 ms at 300 turns) and keeping WebGL contexts over a tab switch (185 - 258 ms per switch with 4 terminals) were not done: both change something visible or readable. Raise them only if the user asks for more; they said of the rest 「텍스트가 가장 큰 부하고 그거 외에는 구지..」.
Open: merge or drop S84 (the user, after the research).

## Stop conditions
- Merging S84: the user's word first, after the research. For the file splits the user's 「머지는 알아서 하고」 was given for the night of 2026-12-27; ask once whether it still holds.
- Deliberate load for a measurement: the user's approval first.

## Reference paths
- `docs/process/S84-output-batching/trd.md` (branch of S84) · `docs/process/S82-split-large-files/README.md`
- `.claude/handoff/attachments/20261227-code-cleanup/`: `hotspot-report.md` (what else costs, measured) · `output-batching/slow-prints.md` · `split-brief-example.md` · `chat-rig/` (typing and streaming rig)

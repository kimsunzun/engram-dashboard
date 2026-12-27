# Output batching, the big-file splits and the bugs found on the way (S84 - S86, S88) are merged; next proposal: the chat wait row that never ends (T-341)

## Know first
- Everything the user asked for in this session is on master (711c6e146). Nothing is half done and no worker runs. The next work needs the user's word.
- Reply in Korean, short, answer first; explain by what happens on screen. The user did not know what "batching" means until it was told as "collect for a few ms, then send once".
- Another session works on S87 in wt2 (`v0.5.0/fix/output-pause`, T-80: pause a terminal that outruns the app). It meets the code of S84 (`src-tauri/src/daemon_client/output_batch.rs`, `connection.rs`).
- Take a new S number right before the claim: S87 was taken by that session within minutes.

## One-line status · next first action
All merged. Next first action (proposal, ask first): T-341 on this branch. Observed (S88 QA, release build, haiku): after a chat agent with history is ended and resumed, "Wait … Ns" counts on, up to 118 s, though nothing was sent. The line is `src/components/slot/RichSlot.tsx`, `const streaming = awaiting || (!turnDone && items.length > 0 && !historyPending)`. Cause not traced; 「미검 추정」: `turnDone` stays false because a replayed history ends without a turn boundary after the resume. Reproduce first.

## What is on master since cd5a5086b
| Topic | Result |
|---|---|
| S84 | terminal output reaches the page in batches: first frame at once, then 5 ms, under 1,024 bytes, always before the next event (ADR-0560). 2,000 printed lines: CPU about -50 %. Survey of other apps: `docs/research/terminal-output-batching-2026-12-27.md` |
| S85 | asset-library `ops.rs` 13,381 -> 538 lines, messaging `service.rs` 13,826 -> 271 |
| S86 | `edit.rs` 5,408 -> 413, agent `library_commands.rs` 5,690 -> 44, `CommandTable::plug`; harness-word gate without line numbers; one hook for "agent cannot be used now" (`useAgentAbsence`); unused code and four npm packages out; T-214; `buildOutputCargo.test.ts` has 60 s |
| S88 | DOM-drawn terminal: short last block and blanks (T-332); two flaky tests were wrong, not the product (T-333, T-335) |

## Open, in the order proposed
1. T-341 - the chat wait row above (a user sees it).
2. T-320 (1) - daemon `rings_without_a_change_send_no_directory_frame` failed in CI again (run 52153660950: 2 frames instead of 1). Likely counts the answer to the first resync; how the directory travels was traced for T-335, see `docs/process/S88-found-by-qa/README.md`.
3. T-342 - the DOM view joins lines after a blank line (`CSI row;col H`). T-343 - vitest teardown error once, watch.
4. T-334 - later items of the refactoring survey (`docs/refactoring/refactor-survey-2026-12-27.md`), after mobile-client and chrome-ui are merged; also the criterion proposed there for the frontend split (T-148: one folder per screen, a screen never imports another screen), a decision for the user.
- Raise the 1,024-byte limit of a batch when a Tauri release has tauri#16786 (16 KiB on Windows; 2.13.1 has not): `MESSAGE_LIMIT`, ADR-0560.

## Verification state
- Every merge had a review and a green full CI run. CI runs that passed only on a second attempt: S86 edit.rs (T-308), S86 library_commands.rs (T-335), S88 (T-320).
- GUI on the release build: S84 all scenes; S88 the DOM view and the covers of terminal, DOM and chat slots, which also covers S86's hook. Re-run of anything: `node scripts/affected-tests.mjs`.
- Reviews were by Claude only except S84's (deep, with codex): the user's setting. Splits: light. Small clean-ups, plug, S88: one lead reviewer, no separate checker, no must finding.
- Not verified: CPU of S84 at one slow line every 31 ms (+23 % in noisy rounds, 2026-12-27). The page gets the same number of messages as in the old build there (1.785 per line in both), so the batch adds none; the CPU was not measured again on a quiet PC. Feel of typing in a real long chat; a real Korean IME.

## Failed approaches (do-not)
- Waiting longer for T-320 / T-335 kinds: the cause was in the fake, not the time (ADR-0038).
- Removing npm packages without the licence gate: it failed only in CI ("replace keys in scripts/licenses/glf.jsonc diverge from what is installed"). Run it, or check that file, whenever `package-lock.json` changes.
- `git add docs` in this worktree: it takes the foreign `structure.html` along (happened once, taken out again before master). Stage by path.
- Two topics' CI at once: a master that moved in code makes the script refuse; merge one after the other.

## Repo state (measured 20261228-052547)
- wt3 = this branch `v0.5.0/fix/chat-wait-row`, cut from origin/master 711c6e146, only this handoff on top. Untracked `docs/process/S52-agent-harness-plugins/structure.html` is not ours: leave it.
- wt6 = `v0.5.0/fix/output-batching`, merged, clean, no longer needed. wt5 and wt7 of this session were removed.
- `target` of wt3 and wt6 deleted: the next build is cold. Drive I: 208 GB free.

## Resume command
`git -C I:/Engram/apps/engram-dashboard-wt3 fetch -q; git -C I:/Engram/apps/engram-dashboard-wt3 log --oneline --first-parent -8 origin/master; git -C I:/Engram/apps/engram-dashboard-wt3 status -sb | head -3; grep -nE "^. T-(341|342|343|334|320) " I:/Engram/apps/engram-dashboard-wt3/docs/tracking.md | cut -c1-200`

## Decisions
User decided:
- (묻지 않음) 터미널 출력 묶기(S84) · 상황: 만들어 두고 머지를 정하지 않음, 다른 앱 조사를 막 시작함 · 선택지 없음 · 고른 것 「ㅇㅇ 조사해보고 관행 따라서 하면 되고」 · 추천과 —
- (묻지 않음) 리팩토링할 곳을 더 찾기 · 상황: 큰 파일 두 개를 나누는 중 · 선택지 없음 · 고른 것 「다른 리펙토링 사항 있나 쭉 확인해봐.」 · 추천과 —
- (묻지 않음) 가끔 실패하는 테스트와 화면 버그(T-332 · T-333)를 언제 고칠지 · 상황: Claude가 나중 목록으로 보고함, 작은 수정 · 선택지 지금 고침 / 나중에 ★ · 고른 것 「t334는 어쩔 수 없다고 치고 332 333은 지금 수정 가능한거 아냐?」 · 추천과 갈림 · 근거: 지금 수정 가능함
- 통과한 브랜치를 묻지 않고 머지할지 · 상황: 전날 밤의 머지 허락이 그 밤에 한한 것이었음, 리뷰·전체 CI(출력 묶기는 QA까지) 통과가 전제 · 선택지 머지 ★ / 안 함 · 고른 것 「ㅇㅇ 전체 통과하면 따로 물어보지 말고 마스터에 머지해.」 · 추천과 같음 · 근거(Claude): 통과 여부가 분명한 기준임 · 조건: 「전체 통과하면」
- 조사에서 나온 리팩토링 6개를 이어서 할지 · 상황: 동작이 거의 안 바뀌는 정리, 결정이 필요한 것 없음 · 선택지 진행 ★ / 안 함 · 고른 것 「나중에 하면되고 바로 할만한건 알아서 하고」 · 추천과 같음 · 근거(Claude): 고칠 곳이 줄어듦
- PowerShell을 띄우는 테스트의 제한을 60초로 늘릴지 · 상황: 추적 기록에는 제한 시간으로 맞추지 않는다고 되어 있었음(ADR-0038), CI를 여러 번 다시 돌림 · 선택지 늘림 ★ / 안 함 · 고른 것 「음? 늘려도됨.」 · 추천과 같음 · 근거(Claude): 속도를 재는 테스트가 아님
Claude decided:
- S84 lands as built: 5 of 10 agent apps with a terminal in a web page batch by time before the page, 3 - 16 ms; the first frame at once is the rarer form, but parallel-code and Alethe moved to it for key echo.
- `send_pipeline` (messaging) stays one function: it plans and records under one state lock.
- S88 was merged though one local `npm test` exited 1 from a vitest teardown error with every test passed: a second full run and CI passed (T-343).
Open: T-148 criterion (the user, after chrome-ui).

## Stop conditions
- Starting any of the open items: the user's word first. The merge permission (「전체 통과하면」) was given for this session's branches; ask once whether it holds for new work.
- Deliberate load for a measurement: the user's approval first.

## Reference paths
- `docs/process/S84-output-batching/`, `S85-split-more-files/`, `S86-refactor-survey-items/`, `S88-found-by-qa/` (README each) · `docs/refactoring/refactor-survey-2026-12-27.md`
- `.claude/handoff/attachments/20261227-code-cleanup/split-brief-example.md` (brief of a file split) · `hotspot-report.md` (what else costs CPU)

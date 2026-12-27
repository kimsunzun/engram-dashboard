# S74 docs cleanup is done and on master; next is fixing the tracking items it found, T-304 first

## What to know first
- The user wants the tracking items fixed next (「끝나면 다음번엔 트레킹들 수정하면 되는데」). Proposed order, told to the user: T-304 → T-310 → T-311. They answered with the handoff only, so the order is a proposal, not a decision.
- Merging to master: the user told this session three times to do it without asking. `global-rules` 「진행」 still says every merge needs approval; a feedback row is recorded (Engram commit d102a99), the rule text is unchanged. Whether it holds for every topic was not asked.
- The fixes are a new topic: a new branch from master and a fresh `S<n>` (`docs/workflow/branch-commit.md`), through `/engram-implement`.
- Answer the question first and keep it short; the user reads pictures rather than text.

## One-line status · next first action
- Status: all three steps of S74 are merged (a1cd0ab2, then 89e0b262 for T-310 and T-311). Nothing of S74 is half done.
- Next: T-304. In `crates/engram-dashboard-daemon/src/link/peer/runtime.rs` `sync_nodes` reads that a handle is in backoff and then calls `Peer::reconnect_now`, which also cuts a live link. `Peer::reconnect_if_waiting` (`crates/engram-dashboard-transport/src/peer.rs`) exists for this and `redial_waiting` uses it. Reproduce with a test first (`docs/conventions/debugging-conventions.md`, ADR-0038). That it is a real defect is 미검 추정 — found by reading only. The two calls differ in one more way: `reconnect_now` also resets the flap count.
- Then T-310: check whether answers of `library.*` and `preset.*` write commands can carry file text or full paths into the log (`command_delivery.rs` `log_late_local`, 512 characters). 미검 추정.
- Then T-311: comment and dead-code leftovers.

## Repo state (measured 20261227-034513)
- I:/Engram/apps/engram-dashboard-wt2, branch v0.5.0/docs/human-pages at ea4c17ee + this handoff commit; before it: level with its origin, 1 behind origin/master (89e0b262, the merge commit) and 0 ahead.
- No tracked changes. Untracked: 167 entries, old handoff attachments and .claude/explain pages of earlier sessions.
- Other worktrees hold open branches: approval-failure-box · library-screen · chat-rerender · ci-speed · needless-work · mobile-client-survey. library-screen touched 22 files under docs/ (measured 2026-12-24) and will meet the moved files at its merge. None was checked for changes to the peer link.

## Verification state
- Full CI run 51988275336 of 93eaa2bb passed on its first attempt; the master push CI 51989187734 of a1cd0ab2 passed; Pages published. 89e0b262 changed docs only and started no CI. Re-run: `node scripts/integrate.mjs start`.
- An earlier full run (51986300992) failed on a PowerShell test at vitest's 5 s limit and passed when its failed jobs were re-run once: T-308.
- Review of c302ecdc: light, one reviewer, FIX with 4 must-fix lines, 64 claims sampled, no lost promise. All must-fix and recommended items were applied in c205bfe1 and not re-reviewed.
- Unverified: the redrawn `docs/human/architecture.html` was looked at by Claude in screenshots (English and Korean at 1280 px, Korean at 400 px), and the user has not said they have seen it; its statements were checked by the worker that drew it only · the contents of `conventions/` and `workflow/` were not compared with the code · 238 of the 250 lines of `docs/research/README.md` were not compared with their reports.

## Failed approaches
- Opening the page with `Start-Process` was interrupted by the user; whether it opened is unknown. They were given `! start "" "I:\Engram\apps\engram-dashboard-wt2\docs\human\index.html"`.
- `adr.mjs` without `--format en` reports every ADR as broken; use the commands in `.claude/skill-bindings/adr.md`.
- A merge message file needs a blank line after the title: a1cd0ab2 has its whole body in the subject. Left as it is.

## Resume command
- `git -C I:/Engram/apps/engram-dashboard-wt2 fetch -q; git -C I:/Engram/apps/engram-dashboard-wt2 log --oneline -4 origin/master; grep -nE '^\| T-3(04|05|06|08|10|11) ' I:/Engram/apps/engram-dashboard-wt2/docs/tracking.md`

## Decisions
User:
- 남은 세 단계(reference/ 없애기 · architecture.md 줄이기 · 사람용 전체 구조 페이지 다시 그리기)를 이어서 할지 · 상황: 문서와 코드 주석을 넓게 고침, 브랜치 작업이라 되돌릴 수 있음 · 선택지 진행 ★ / 안 함 · 고른 것 「ㅇㅇ 다 해줘. 내가 결정해야되는게 있음?」 · 추천과 같음 · 근거(Claude): 앞 세션에서 승인된 순서임
- (묻지 않음) master 머지를 누가 정할지 · 상황: Claude가 머지만 승인을 받겠다고 했음, 2026-12-17에는 「마스터만 나한테 승인받으면됨」으로 정했음, 머지는 되돌리기 번거로움 · 선택지 머지는 승인받기 ★ / Claude가 알아서 머지 · 고른 것 「머지도 너가 알아서 하면 됨.」 · 「커밋 푸쉬 머징까지 알아서 진행하면 될듯」 · 「음? 머지같은건 알아서 전부하고」 · 추천과 갈림
- (묻지 않음) 버그로 의심되는 것의 처리 · 상황: 문서를 코드와 대조하다 나온 의심, 재현은 안 됨 · 선택지 없음 · 고른 것 「그리고 버그? 있을만한건 트레킹에 적립하고.」 · 추천과 —
- (묻지 않음) 문서 정리 다음에 할 일 · 상황: 새 추적 항목 T-304 ~ T-306 · T-310 · T-311이 생김 · 선택지 없음 · 고른 것 「끝나면 다음번엔 트레킹들 수정하면 되는데」 · 추천과 —
- 트래킹 수정을 이 세션에서 이을지 · 상황: 문서 정리는 끝났고 이 세션의 맥락이 길어짐 · 선택지 핸드오프 ★ / 이어서 작업 · 고른 것 「핸드오프해.」 · 추천과 같음 · 근거(Claude): 다른 주제이고 필요한 내용은 tracking.md에 있음

Claude:
- `architecture.md` keeps a one-line index of I1–I14 with a pointer to each full comment, because code, ADRs and reviews cite the numbers. Dropped: removing the invariants from the document altogether.
- App-wide popup and dialog rules of the old document went to `docs/conventions/ui-rules.md` R18–R23, since someone writing a new popup would not meet the comment of an existing one.
- ADR-0197 (per-topic structure documents) is marked partly replaced by ADR-0545.
- The CI timeout was written into T-308 and no limit was changed (ADR-0038).

Open (ask the user, one at a time): draw the other six picture pages the same way (asked 2026-12-27, not answered) · a page of their open decisions and hand checks · `process/` → `specs/` · the 28 Proposed ADRs · `refactoring/` into `research/` · 42 tracked files in `_wip/` · trimming `tracking.md` · T-305 (unix lock file readable by other accounts or not).

## Stop conditions
- T-304 cannot be reproduced by a test: report that and ask before changing the code.

## Reference paths
- `docs/tracking.md` rows T-304 to T-311 · `docs/architecture.md` · `docs/process/S74-human-docs/README.md` (what is left of the docs topic) · `docs/workflow/branch-commit.md`

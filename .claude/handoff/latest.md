# S53 tray-only launch — TRD reviewed + ADRs written; coding U1·U2·U3·U8 done (U4–U7 + GUI QA left)

## First, know this
- The user is irritated by repeated questions on the same topic. **Do not re-ask decided topics.** In particular "Quit while the daemon is starting / attaching" is CLOSED: user's final words 「그냥 강제종료해 … 최종결론이 뭐야」 → Quit always ends the daemon (graceful request, kill at the 3 s+1 s bound; a starting daemon is killed at once; an attach-moment overlap may get a kill instead of a graceful stop — accepted; only a pid that is not our daemon is never touched). New edge cases in that area: fix silently in code if cheap, otherwise add to accepted residuals — never ask.
- Only ask the user about things that change user-visible behavior/policy and are not yet decided (user-facing-rules §결정 규율).
- All commits are local; nothing pushed (branch ahead 32 at save time).

## One-line state · next first action
- State: PRD 0.5.2 / TRD 0.5.4 reviewed (deep, PASS with holds); ADR-0442…0446 written; failure-reporting convention doc + binding pointers; coding units U1, U8, U2, U3 committed, each with code review + full-regression QA PASS.
- Next first action (proposal): decide the pre-UI command gate scope from the inventory (below), apply it to TRD U5 (re-review only that delta), then continue /engram-implement with U4 → U5 → U6 → U7, then GUI QA G1–G14 (+ run discovery::tests::real_wmi_spawn_smoke — user allowed it).

## Repo state (measured 2026-12-03 23:46 before this handoff commit)
- Worktree I:/Engram/apps/engram-dashboard-wt2, branch `v0.5.0/feat/tray-only-launch`, HEAD `48daa2f0`, vs upstream: behind 0 / ahead 32 (unpushed), no tracked changes. Untracked: old .claude/handoff/attachments/* and history (pre-existing), root `bindings/` (pre-existing, Oct 20, not ours), `.claude/handoff/attachments/s53-trd-review-2026-12-03/` (review files, decisions, inventory — untracked on purpose).
- Key commits: TRD/PRD revisions 926b6494…a8df2d05 · conventions c273dc76 · ADRs (worker) up to 5b3d23fc · U8 b4f340f7 · U1 923a2c9e · U2 5dc0555e · U3 162db1b1 · tracking 48daa2f0.
- Also committed in I:/Engram (separate repo): feedback rows in core/claude-global-shared/skills/engram-qa/feedback.md (2) and engram-review/feedback.md (1, corrected).

## Verification state
- Ran (per unit, by qa workers via scripts/run-detached.ps1): full regression = CI backend + gates + frontend locally; U3 also shell real-daemon lane (stop_smoke 4/4). Last: U3 PASS — workspace 7226 passed, lib_unit 1569, npm 3041, gates 34/34, mutation 2/2 caught. Re-run: qa binding 「전체 회귀」 (.claude/skill-bindings/qa-verify.md).
- Not verified: anything at runtime (GUI scenes G1–G14 not run); production block_on start paths only by multi-thread tests; discovery::tests::real_wmi_spawn_smoke NOT run (user allowed it on 2026-12-03 — run in next QA); unix paths not executed (Windows host).
- Uncommitted: none. Gate-not-passed diffs: none.

## Failed approaches (do-not)
- Do not re-open the Quit-kill design or the stop-marker idea (no precedent; user's condition not met). Do not ask about attach/Quit/band-cause timing windows.
- Do not keep patching recurring review classes case by case; for internal timing classes decide as main (feedback row logged).
- Coder workers exceed 500k tokens on big units (U3 coder hit 604k) — use a fresh fix coder for review rounds.

## Resume command
- `git -C I:/Engram/apps/engram-dashboard-wt2 log --oneline -12` and read `docs/tracking.md` T-160.

## Decisions
User decided (this session, 2026-12-03):
- Class 1 (requests during UI build) · 선택지 guard / natural · 고른 것 「그냥 만드는 도중에 뭐가 들어오면 그냥 자연스럽게 놔둬」 · 추천과 갈림 (Claude first proposed build-hidden-then-show).
- UI never starts the daemon; app (tray) process starts it at launch · 상황: convention survey (Podman/SyncTrayzor/Syncthing Tray/Rancher start at app launch, never on window open) · 고른 것 「결론은 UI가 데몬을 자동 실행시키는 구조는 아니라는거지?」→ yes · 추천과 같음.
- Setting "Start daemon on launch" (default on) in the tray menu · 고른 것 「트레이 메뉴에 있게 하는걸 원했음」 · 추천과 같음.
- Tray menu: 「메인 창 열기」(Open main window) · daemon item with 켜는 중…/끄는 중… disabled · ✓로그인 시 시작 · ✓시작 시 데몬 켜기 · 「종료」(Quit) · 고른 것 「메인 창 열기? 차라리 그게 좋지 않나?」, quit 「그냥 종료가 심플하려나」 · 추천과 갈림 (Claude proposed 「Engram 열기」/「Engram 종료」).
- Display name stays "Engram" · 고른 것 「어 맞추고」.
- Stop-end down push tagged with the daemon identity (fix the 5 s mis-display) · 고른 것 「A 고쳐」 · 추천과 같음.
- UD3: UI build failure keeps tray + daemon, shows a restart notice · 고른 것 「UI 실패한다고 트레이를 왜 종료해 안내는 해야겠지」 · 추천과 같음.
- Quit vs starting daemon: kill by captured pid + start time (Bazel precedent); stop-marker rejected (no precedent) · 조건: 「니 주장으로 하는곳이 많으면 진행해」 (not met) · then final 「그냥 강제종료해 … 최종결론이 뭐야」.
- S2-D7 Quit vs ready daemon: kill at the Exit bound · 고른 것 「ㅇㅇ 그렇게해」 · 추천과 같음; 3 s grace to be measured in QA G14.
- Failure-reporting rule: one convention doc docs/reference/failure-reporting-conventions.md, pointed to by implement/review bindings; CLAUDE.md gets no per-rule line · 고른 것 (codex consult, then research) 「ㅇㅇ 이해했음」.
- Band 「Reconnect」 starts the daemon when it is off (A; convention SyncTrayzor/Podman in-window Start) · 고른 것 「A처럼 보통 켜주기가지 한다는거지?」→ 「ㅇㅇ」 · renaming to 「데몬 켜기」 when off: open, check code next session.
- real_wmi test allowed · 「ㅇㅇ 실험은 허락해.」
- CLAUDE.md wording: convention check order docs/reference → docs/research → OSS source (workers allowed) · 「문구는 너가 딱히 문제없음 수정하고」.
Claude decided:
- Pre-UI LLM show answers at once (building/shown/failed), no wait (M28) — rounds 4–6 kept finding reply-timing cases.
- Weak-rated ADR rejections kept as designed: tray item acts as rendered; no modal for failures nobody started; pre-UI window-creating commands build the UI hidden first.
- U3 review holds (identity settle before Connected; stale cause after re-add; queue pairing) → fix in later units without asking.
Undecided:
- Pre-UI command gate scope (user wants ONE rule: any command needing the UI builds it hidden first; user asked 「리서치 해봐」). Inventory: `.claude/handoff/attachments/s53-trd-review-2026-12-03/pre-ui-command-inventory.md`. Findings: 36 shell bus verbs (① model-only 17, ② OS window 10 — 8 misbehave pre-UI, ③ 0, ④ read 9); 3 webview verbs on the bus (tab.next, slot.empty, referenceGraph.show — move into the shell block to empty class ③ on the bus); 48 in-page __engramCmd (9 true webview-state, unreachable pre-UI by design ADR-0167; agent.kill and connection.* have no bus verb). Gate points: wrap WindowHost + WindowControl ports in command_ports (commands/layout.rs) — every call except close builds the UI hidden first (also claim_spare; not window.close if_empty); slot.popout to an existing pop-out also needs the gate (TRD §5-5 misses it); per-label window verbs' "no OS window" answer (TRD) contradicts the one-rule wish → change. This is a direction the user already gave; next session: write it into TRD U5, re-review that delta, no new user question needed unless a user-visible trade-off appears.
- 「Reconnect」 label when the daemon is off.

## In progress
- None running.

## Worker threads
- codex threads used this session are past their targets; start new calls next session.

## Stop conditions
- Pushing/merging to master (needs CI green + user ask).
- Any change to a user-visible behavior not covered by the decisions above.

## Reference paths
- docs/process/S53-tray-only-launch/{prd.md, trd.md} (TRD §5–§6, §9-1, §14 tests, §15 units, §16 decisions)
- docs/decisions/0442–0446 · docs/reference/failure-reporting-conventions.md · docs/tracking.md T-160 (holds, carry-overs U4/U6/U9)
- .claude/handoff/attachments/s53-trd-review-2026-12-03/ (user-decisions-2026-12-03.md, pre-ui-command-inventory.md, review rounds, u3-coder-summary.md)

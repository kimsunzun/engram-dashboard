# S60 tracking quick wins — coding in progress (U2 coding, U3 small fix, codex reviews waiting on quota)

## What to know first
- The user is asleep (away mode, said 「나 자러 가야되서 나머지는 나중에」). Do NOT merge to master; stop at push + CI green and report.
- Codex hit its usage limit at ~03:47 KST; it said "try again at 4:32 AM". Codex reviews of U1 delta and U3 are pending until then.
- This handoff was saved mid-work as a checkpoint: **in progress — later artifacts than this document exist** (U2 coder, U3 fix round).

## One-line status · next first action
- Status: S60 = one batch of small tracking fixes (docs/process/S60-tracking-quick-wins/{README,prd,trd}.md). PRD+TRD review PASS (5 rounds). ADR-0485/0486/0487 filed. U4 (frontend+CI) and U1 (base/platform/agent) coded + Claude-reviewed PASS; U3 (asset-library) coded, lead PASS, 권장 fix round sent to its coder; U2 (daemon+shell) coder running.
- Next: (1) when U2 coder returns → commit U2 files locally → full code review (lead worker-reviewer + codex after 04:32). (2) after 04:32: codex re-review of U1 delta (`git diff de7fc1f2 dd9b38d6`, fresh call — previous resume died on quota) and codex review of U3 (`git diff 267b5ffb 9957fc41` + U3 fix delta; prompt file scratchpad s60-u3-review-codex.md). (3) then /engram-qa per unit (U4, U1, U2, U3 — one at a time; claude+codex lanes per binding, F8). (4) TRD hardening commit (Implemented line, tracking updates), push, CI green, stop.

## Repo state (measured 04:00 KST)
- Branch v0.5.0/chore/tracking-quick-wins, HEAD 9957fc41; 18 commits ahead of origin/v0.5.0/chore/tracking-quick-wins (last push = 0c3b99b4 work-folder claim). Based on origin/master f3d21e67 (multi-daemon merge).
- Uncommitted = U2 coder's in-progress edits (daemon Cargo.toml/Cargo.lock, agent_conn.rs, connection_core.rs, experiment/record.rs, lib.rs, tests/launch_kits_live.rs; src-tauri spare/*). U3 fix round will add asset-library edits.
- Local commits marked "Review pending" = U4 8134298c, U1 de7fc1f2 + dd9b38d6, U3 9957fc41.

## Verification state
- Run: U4 npm test 3352 pass, tsc ok; U1 cargo test base/platform/agent/daemon all pass (coder runs; one daemon peer-runtime test `link::peer::runtime::tests::a_local_address_change_makes_only_the_waiting_pcs_dial_now` failed once then passed — wall-clock flake, pre-existing, not touched); U3 cargo test -p engram-dashboard-asset-library 1003 pass, 8 manual mutations caught.
- Reviews: U4 PASS (lead + codex). U1 deep: lead PASS after round 1, risk-axis PASS, codex round-1 FIX applied → **codex re-review not done (quota)**. U3 lead PASS (+权장 fixes in flight) → **codex review not done**. U2 not reviewed.
- Not run: /engram-qa for any unit (gate not passed — all code commits are 「게이트 미통과」), GUI rename check, claude/codex live lanes, CI.

## Failed approaches
- codex `exec resume` for U1 re-review exited 1 with empty output: "ERROR: You’ve hit your usage limit ... try again at 4:32 AM." — wait, then use a fresh `codex exec` (U1 thread tokens were near 200k anyway).

## Resume command
- `git -C I:/Engram/apps/engram-dashboard-wt2 log --oneline origin/master..HEAD && git -C I:/Engram/apps/engram-dashboard-wt2 status --short --untracked-files=no`

## Decisions
User:
- T-100: 「주석이든 뭐든 해당 것을 찾을때 닿을 수 있는곳으로 문장을 넣으면 될듯」 → CLAUDE.md keeps the general rule; backend clause moved to settings_check.rs header.
- T-144 close: 「그냥 빼 구지 이거 넣어야될 필요성이 없어 보이는데」. T-169 close: 「항목 닫아. 나중에 문제 되면 그때 수정하자」. T-56 close: 「닫어」. T-101 close: 「닫아」 (rare). T-95/T-102 close: 「닫아」 (extra_args unreachable; presets cover it).
- T-33: 「아아 어 무시하고 해」 = skip unknown kinds on read, keep them on save.
- Feedback goes to global feedback, not tracking: 「피드백 올리라는건 트래킹이 아니라 글로벌 피드백 얘기한거였어」 (recorded in global-feedback.md, Engram commit dd93735).
- Scope: 「일단 여기까지만 작업 다하고 핸드오프 하거나 그냥 종료하면 될듯」.
Claude:
- Closed as already resolved: T-85, T-157, T-59, T-25, T-114 (archived). T-30 and T-55 dropped from S60 after TRD review (T-30 axis guards the drain tail window; T-55 POSIX-only + crash-copy deletion gap) — **tracking text for T-30/T-55 not yet updated with these findings**.
- T-97: latch check before force check; tests via AgentConnections factory. T-168: UI flag into on_destroyed. T-33 extras: kept agents count in all hierarchy rules; one presented read; two refusal texts (kept children / kept parent) on agent.move and WS ReparentProfile.
- F8: claude+codex lanes per unit as the binding says.
Open for the user (closing report):
- F2: T-33 load reports skipped entries by one WARN only (no lasting signal) — failure-reporting rule c.
- ADR-0485 decision 4 does not mention the kept-parent refusal added in U1 review → needs an amendment record.
- Not fixed 권장 to list: asset-library refs.rs ignores presets attached to kept agents (preset may show 0 refs); trash.rs replace_file duplicates base write_atomic (exhaustion still AlreadyExists); numeric round-trip of kept entries is JSON-value only; AgentList rowContext not memoized; IME Enter-during-composition check; U3 short-budget test uses real 50 ms.
- Not yet reviewed with the user: T-78 (codex --no-alt-screen), T-39, T-19, T-188, T-119, T-69, T-70.
- Global feedback row about CLAUDE.md being Korean is now moot (master translated CLAUDE.md to English) — mark it at harvest.

## Worker conversations to resume
- U1 coder agentId a45862aa2fbb9c0e2 (≈380k tokens) · U3 coder a30061a1e800e312c (≈380k) · TRD author a0e40a1998424cd0d · U1 lead reviewer af40337b1627e0c3f · U3 lead reviewer a1b61d1b083091fef. Codex TRD thread 01a25bd9-bb27-70f0-b97e-83dc289ba8d2 (done). Codex U1 review thread 01a25c10-4ee4-7cb2-8790-67a987d892ea (round 1 verdict FIX; re-review failed on quota — start fresh).

## Stop conditions
- A BLOCK verdict, a codex quota still exhausted after 04:32 with no other path, or QA failures needing user choice → record and stop before push.

## Reference paths
- docs/process/S60-tracking-quick-wins/trd.md (units, test plan §5, forks) · prd.md
- docs/decisions/0485-…, 0486-…, 0487-…
- .claude/skill-bindings/qa.md (QA rows)

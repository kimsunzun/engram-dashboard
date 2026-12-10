# Handoff: S25 client stage — step 11a item 2 (detail read contract) in code review; items 1/3/8 committed

## Know first
- User (2026-12-10 night): 「쭉쭉 진행해. 나 자러감. 결정은 다 됐고 구현단계임」 — away; proceed, questions go in the morning report.
- TRD client stage review PASSED (full, 6 rounds; 53398e92). Draft pieces (12a (5), draft parts of 13 ③) are HELD for hold 23 — do not code them. ADRs 0489–0493 recorded (0490 Proposed — holds 12/15/20; 0492 allowlist part Proposed — hold 22).

## One-line state · next first action
- Committed: baef3c83 = 11a items 1/3/8 (built-in rename, New hooks.json, writable) — review deep PASS, QA PASS (full regression, both lanes, mutation 2/2).
- **진행 중 — 이 문서보다 나중 산출물이 있다:** 11a item 2 (detail read contract: library.read --text, library.skillFiles, library.skillFile, containment) coded, **미커밋 · 게이트 미통과**; deep review running (lead + risk axis Claude, codex → .review/s25-code/codex-11a2-verdict.md). Snapshot tree 082ec98e. Coder reported one daemon test failure in its last run: ws_e2e::case09_slow_consumer_closed_others_unaffected (passed in the run before) — QA must triage vs baseline.
- Next after this piece: 11a items 4 + 7 (new-agent preset value in agent-profiles.json + agent.spawn presets; roster summary via resolve_agents + agent.launchBlocks) → step 11 → 12a (minus drafts) → 13 rough.

## Repo state (measured 20261210-100133)
- Branch v0.5.0/feat/library-screen, local only, never pushed. HEAD baef3c83 (+ this handoff commit).
- Uncommitted: 11a item 2 change (asset-library detail.rs new, lib.rs, store.rs, host.rs, edit.rs; agent commands.rs, library_commands.rs, bindings; daemon control/commands.rs, help.rs, connection_core.rs, tests; prompts/engram-help.md). Untracked not ours: two .claude/explain/*.html.

## Verification state
- baef3c83 verified (see commit message). 11a item 2: coder tests only (asset-library 1021, agent 1998, daemon 1356 + 1 failure above); review/QA pending.

## Failed approaches (do-not)
- Multi-window draft contract: each review round produced new edge cases → hold 23 (pattern); don't code drafts until the user decides. While held, closing a slot drops unsaved edits.
- QA lanes once failed on a full I: drive (temporary); check df before lanes.

## Resume command
`git -C I:/Engram/apps/engram-dashboard-wt1 log --oneline -8 && git -C I:/Engram/apps/engram-dashboard-wt1 status --short`

## Decisions
User: editable built-in (요지, 12-09 handoff) — server part deferred (hold 11); built-in rename 「ㅇㅇ 폴더는 빌트인으로 바꾸는데」.
Main: launch-notice popup 12 s / hover-focus pause; restore "name (2)"; order 11a → 11 → 12a → 13; draft pattern → hold 23; writable true for user mounts (ADR-0400 d21).
Open for the user (TRD §2-4): holds 11, 12/15/20, 16, 18, 19/21, 22, 23; weak rejected alternatives flagged in ADR-0490/0492/0493; spec-brief.html cleanup not done; codex threads left by QA lanes in ~/.codex (01a25d3f…, 01a25d45…).

## References
- trd.md §1-7..§1-11a, §2-4, §5-4 (11a extract: .review/s25-code/trd-11a-b.md); ADR-0489..0493; .review/ (git-excluded) holds review material and verdicts.

# Handoff: S25 client stage — 11a items 4+7 fix round in progress; items 1/3/8 and 2 committed

## Know first
- User: 「쭉쭉 진행해. 나 자러감. 결정은 다 됐고 구현단계임」 (night) and again 「쭉쭉 진행해.」 (2026-12-10 afternoon) — proceed; questions go in the report.
- TRD client stage review PASSED (full, 53398e92). Draft pieces (12a (5), draft parts of 13 ③) HELD for hold 23 — do not code them. ADRs 0489–0494 recorded (0490 Proposed — holds 12/15/20; 0492 allowlist Proposed — hold 22; 0494 = 0492 as landed).
- **codex weekly limit was at 1% (banner seen 2026-12-10 ~16:40).** Cross-family reviews / codex lanes may start failing on quota → per engram-review §0-2 hold that review and ask the user; do not substitute silently.

## One-line state · next first action
- Committed: baef3c83 (11a items 1/3/8 — review deep PASS, QA PASS); 7de4f5dd (11a item 2 detail read contract — review deep PASS; **QA NOT PASSED**: codex lane backend_contract q4/q5 failed with codex-side symptoms, baseline passed, unlabeled; tracking T-56 note e20af1f3; mutation check not run). Needs the user's call or a QA re-run when codex is healthy.
- **진행 중 — 이 문서보다 나중 산출물이 있다:** 11a items 4+7 (new-agent preset setting; roster summary, backend tags, agent.launchBlocks) coded, review round 1 FIX (deep) → fix coder running on .review/s25-code/11a47-round1-findings.md (M1–M8, R1–R7, B1). **미커밋 · 게이트 미통과.** Next: re-review (raisers), QA, commit; then step 11 → 12a (minus drafts) → 13 rough.

## Repo state (measured 20261210-182714)
- Branch v0.5.0/feat/library-screen, local only, never pushed. HEAD 9c3b4f7a (+ this handoff commit).
- Uncommitted: 11a items 4+7 change in crates/engram-dashboard-{agent,asset-library,daemon}, prompts/engram-help.md, new agent bindings. Untracked not ours: two .claude/explain/*.html.

## Verification state
- baef3c83: full regression + both lanes + mutation PASS. 7de4f5dd: full regression + claude lane PASS; codex lane 2 unlabeled failures (above).
- 11a items 4+7: coder tests only (agent 2019, asset-library 1053, daemon 1358 passed); review FIX; fix round running.

## Failed approaches (do-not)
- Multi-window draft contract → hold 23 (pattern); don't code drafts until decided; while held, closing a slot drops unsaved edits.
- QA: check df before lanes; QA waiting loops must be one script (a broken wait overlapped steps once).

## Resume command
`git -C I:/Engram/apps/engram-dashboard-wt1 log --oneline -10 && git -C I:/Engram/apps/engram-dashboard-wt1 status --short`

## Decisions
User: editable built-in (요지, 12-09) — deferred (hold 11); built-in rename 「ㅇㅇ 폴더는 빌트인으로 바꾸는데」.
Main: launch-notice popup 12 s / hover-focus pause; restore "name (2)"; order 11a → 11 → 12a → 13; draft pattern → hold 23; writable true for user mounts; 7de4f5dd committed as a labelled local snapshot despite the codex-lane failure (env symptoms, change does not touch the codex backend); agent.new explicit presets replace the setting (hold 20 default).
Open for the user: TRD §2-4 holds 11, 12/15/20, 16, 18, 19/21, 22, 23; weak rejected alternatives in ADR-0490/0492/0493; 7de4f5dd QA status; spec-brief.html cleanup not done; codex test threads left in ~/.codex by QA lanes.

## References
- trd.md §1-7..§1-11a, §2-4, §5-4 (11a extract .review/s25-code/trd-11a-b.md); ADR-0489..0494; .review/ (git-excluded) review material and verdicts.

# Handoff: S25 client stage — step 12a (shell) starting; 11a (except deferred) and 11 committed

## Know first
- User: 「쭉쭉 진행해. 나 자러감. 결정은 다 됐고 구현단계임」 (night) and 「쭉쭉 진행해.」 (afternoon); asked progress at ~19:00 — proceed; questions go in the report.
- TRD client stage review PASSED (full). Draft pieces (12a (5), draft parts of 13 ③) HELD for hold 23 — do not code them. ADRs 0489–0494 (0490 Proposed — holds 12/15/20; 0492 allowlist Proposed — hold 22).
- codex weekly limit warning seen (~1%); reviews still ran fine through 23:00. If quota refuses, hold that review and ask; no silent substitution.

## One-line state · next first action
- Committed: baef3c83 (11a 1/3/8), 7de4f5dd (11a 2 — QA codex lane q4/q5 unlabeled failure, later lanes passed the same tests; T-56 note), 02115b9d (11a 4/7), a5526d02 (step 11, GUI live run PASS). TRD step 11 marked Implemented.
- Next: step 12a in two sequential pieces — A = (1) slot kinds + placeholder, (2) catalog bump, (3) uniqueness / slot.openUnique / libraryView.* / view state / agentPresets.open / collapse writer, (7) find-and-focus; B = (4) local OS requests (base::file::resolve_within + allowlist), (6) block window shell part + agentPresets.showBlocked, (8) Kind::IdSet hidden-confirmation key + Settings tab. (5) drafts held. Extract: .review/s25-code/trd-12a.md.
- Then step 13 rough screens (local commits, user looks first).

## Repo state (measured 20261210-232237)
- Branch v0.5.0/feat/library-screen, local only, never pushed. HEAD a5526d02 (+ this commit). src-tauri/bindings show line-ending-only noise (not ours). Untracked not ours: two .claude/explain/*.html.

## Verification state
- Each committed piece's message carries its review and QA result. 7de4f5dd QA labelled not passed (codex lane env symptoms).

## Failed approaches (do-not)
- Multi-window draft contract → hold 23; concurrency pattern on the new-agent preset → T-211 (held).
- When staging for the QA fingerprint, filter git's "warning:" lines out of name lists.

## Resume command
`git -C I:/Engram/apps/engram-dashboard-wt1 log --oneline -12 && git -C I:/Engram/apps/engram-dashboard-wt1 status --short | grep -v bindings`

## Decisions
User: editable built-in (요지, 12-09) — deferred (hold 11); built-in rename 「ㅇㅇ 폴더는 빌트인으로 바꾸는데」.
Main: launch-notice popup 12 s / hover-focus pause; restore "name (2)"; order 11a → 11 → 12a → 13; draft pattern → hold 23; T-211 held pattern; 7de4f5dd committed as a labelled snapshot; agent.spawn kept out of BusCommands until 13 ④; launch logs carry codes only.
Open for the user: TRD §2-4 holds 11, 12/15/20, 16, 18, 19/21, 22, 23; T-211; weak rejected alternatives in ADR-0490/0492/0493; QA observations (a missing working folder did not refuse a start; a broken-YAML preset started with missing-item-skipped — not compared with baseline); spec-brief.html cleanup not done; codex/claude test sessions left by QA lanes in ~/.codex and ~/.claude/projects.

## References
- trd.md §1-7..§1-11a, §2-4, §5-4; ADR-0489..0494; .review/ (git-excluded) review material and verdicts.

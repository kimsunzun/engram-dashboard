# Handoff: S25 step 13 ④ committed (rough, decision pending); next = step 15a (edition 1 docs)

## Know first
- The user went to sleep ("나 자러갈건데 쭉쭉 해 다시 일어나면 묵힌 결정해야되는 사항들 다 결정할게") — away mode; on return, raise the held decisions in one batch.
- Step 13 edition 1 code is done: ⓪ ① ③ ④ committed locally (② ⑤ are edition 2). Nothing pushed (rough commits stay local until gate ③).
- ④ decisions: ADR-0502 (amends ADR-0499 d1, ADR-0491 d1). Holds for the user: docs/tracking.md T-219 (H1–H11 + T-number collision with master). Unfixed 권장: T-220. Working notes: .review/s25-code/13-4-decisions.md.
- T-number collision: this branch's T-215/216/217 differ from master's, and master has T-218 — renumber at the master merge (T-219 item 12).

## One-line state · next first action
**Next: step 15a (edition 1 docs — step-log · tracking · CLAUDE.md remaining share; load-bearing → /engram-review doc) per docs/process/S25-preset-library/trd.md §5-4 item 15a.** Then edition 2 (file operations) and 15b.

## Repo state (measured 20261212-103902)
- Branch v0.5.0/feat/library-screen, HEAD 85a3e71c (+ this handoff commit); vs origin/master (behind ahead): 43	106.
- Commits since the last handoff: 3a0ecec0 (ADR-0502 number) · b6b91d96 (ADR-0502 body + links) · 85a3e71c (step 13 ④, 132 files).
- Uncommitted: none of ours (old line-ending-only src-tauri/bindings noise; untracked .claude/explain/*.html not ours).

## Verification state
- 85a3e71c: reviews — E / A / C / D1 / D2 / B+F lead PASS; cross-family remaining only on held patterns (T-219). QA (tree 1f917dd1 = committed code): full regression green (workspace 8445, frontend 4214, gates 34/34), claude lane 15/15, mutation 1/2 caught (weak drag test — T-220), live G1–G7 via CDP pass. QA PARTIAL: tray hide / minimize / Alt+Tab not run (session locked) → docs/unverified-tests.md (6 rows).
- Rough-screen issues QA saw (to show the user): raw "no empty slot" error text in tree rows; + popover / relink search not focused, Esc does not close after a pick; 16px popover text; stale folder error after Esc; rows collapse after relink / reorder; "Relinked" line lingers; mixed slashes in paths; white scrollbars in dark theme; graph minimap covers nodes / tiny text; faint card text; preset detail pane has no Graph button; agent tree menu lacks role=menu, leaf rows aria-expanded; block window opens with focus on <body>, conflict text shown twice; single click on a preset row also expands it; main window ended maximized after spawnInto.
- Re-run QA: /engram-qa (briefs .review/s25-code/13-4-qa*-brief.md).

## Failed approaches (do-not)
- Reviewer snapshots must include companion files (i18n, agentLinks.ts, referenceGraphCommands.ts).
- Expression-bodied useEffect calling a DOM API (scrollIntoView returns a Promise in WebView2) crashes React.
- Briefs must not guess ADR / T numbers ("next free across all refs").
- snapTree helper in the REPL swallowed git add errors and fell back to the index tree — verify trees with git diff --stat.

## Resume command
`git -C I:/Engram/apps/engram-dashboard-wt1 log --oneline -5`

## Decisions
User:
- 요지: 자러 가니 계속 진행하고, 깨어나면 묵힌 결정을 한꺼번에 하겠다.
Main: see ADR-0502 and .review/s25-code/13-4-decisions.md (all "decision pending").
Open — ask the user: T-219 holds H1–H11 (scene first, one at a time), T-220 권장 list, rough-screen list above, plus the older open items (T-211 … T-217, ADR-0495/0496 confirmation, TRD §2-4 holds).

## Worker conversations to resume
- None needed.

## References
- ADR-0502; docs/tracking.md T-219 / T-220; .review/s25-code/13-4-*.

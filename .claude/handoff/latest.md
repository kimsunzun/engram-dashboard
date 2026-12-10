# Handoff: S25 client stage — step 12a piece A failed QA on the placeholder (focus ring, title colour); fix coder was running when the user paused

## Know first
- The user paused the run at 2026-12-11 ~02:29 (「일단 핸드오프 할 수 있으면 핸드오프 하자.」) after asking overall progress and whether codex reviews ran (they did — every TRD and code review was full/deep with codex; verdict files under .review/).
- TRD client stage review PASSED (full, 53398e92). Draft pieces (12a (5), draft parts of 13 ③) are HELD for TRD §2-4 hold 23 — do not code them. Concurrency pattern on the new-agent preset → tracking T-211 (held).
- ADRs 0489–0494 (0490 Proposed — holds 12/15/20; 0492 allowlist part Proposed — hold 22; 0494 amends 0492 as landed).
- codex weekly-limit warning was seen (~1%) at 16:40 on 12-10; codex reviews still ran through 02:00. If quota refuses, hold that review and ask the user (no silent same-family substitute).
- Overall estimate given to the user: ~40% of the S25 client stage by work volume (TRD + 11a + 11 done; 12a in progress; 13 edition 1 — the biggest part — not started).

## One-line state · next first action
**12a piece A (items 1, 2, 3, 7) is 미커밋 · 게이트 미통과.** Review: deep PASS after 3 rounds (codex + lead + risk axis). QA (live run) FAILED on the PendingScreenSlot placeholder: (1) no focus ring — `outline-none` mixed with `focus-visible:outline…` (Tailwind 4); (2) title span has no colour class → black on dark. Also: presets panel name differs from the tab name after relaunch (presetsAgentName reads the live agent list); no test at exactly MAX_SAVED_BYTES (mutation survived at library_view.rs:516). **진행 중 — 이 문서보다 나중 산출물이 있을 수 있다:** a fix coder was sent those 4 items at ~02:24 and may still be editing the tree. Next: check its result / the tree (`git status`), then a light re-review of the fix, re-run QA (full regression + the live-run steps touched: placeholder ring/colour, presets panel name), then commit with the QA fingerprint (stage EXACTLY the measured file list — filter git "warning:" lines; leave src-tauri/bindings line-ending-only files out).
After that: 12a piece B = (4) local OS requests (base::file::resolve_within + open allowlist), (6) block window shell part + agentPresets.showBlocked (shell keeps the last human launch's reasons), (8) Kind::IdSet hidden-confirmation key + Settings tab. Then step 13 edition 1 rough screens (local commits; the user looks before polish). Step 13 ④ also carries the step-11 hand-overs (TRD step 13 "Handed over by step 11").

## Repo state (measured 20261211-023016)
- Worktree I:/Engram/apps/engram-dashboard-wt1, branch v0.5.0/feat/library-screen, **local only, never pushed**. HEAD da8893e7 (+ this handoff commit). Upstream origin/master was merged at 33ee534e.
- Uncommitted (12a piece A): 34 modified files outside src-tauri/bindings (layout/*, state/*, commands/*, ui_text.rs, lib.rs, tests, prompts/engram-help.md, src/* store/slots/layout/i18n) + untracked new files: src-tauri/src/layout/{find_focus,library_view}.rs, src-tauri/src/commands/library_view.rs, src/slots/{PendingScreenSlot.tsx,focusReport.ts,focusReport.test.ts}, 9 new src-tauri/bindings (AgentPresetsCollapse, AgentPresetsNotice, LibraryCollapseNotice, LibrarySelection, LibrarySelectionRow, LibraryViewNotice, LibraryViewState, SlotGeneration, ViewStates).
- src-tauri/bindings/*.ts mostly show line-ending-only "M" noise (empty `git diff --ignore-cr-at-eol`) — not real changes.
- Untracked not ours: .claude/explain/2026-11-14-living-reference-structure.html, structure-viewer-mockup.html.

## Verification state
- Committed and verified: baef3c83 (11a 1/3/8 — QA PASS incl. lanes, mutation), 02115b9d (11a 4/7 — QA PASS incl. lanes, mutation), a5526d02 (step 11 — QA PASS incl. GUI live run, mutation).
- 7de4f5dd (11a item 2): review PASS; **QA labelled not passed** — codex lane backend_contract q4/q5 failed with codex-side symptoms (app-server not ready, weekly-limit banner), baseline passed; the same tests passed in the next two QA runs (likely environmental, unconfirmed); mutation not run for that piece. Tracking T-56 note.
- 12a piece A: QA run 1 = full regression PASS (workspace 8329, frontend 3399), lanes n/a, mutation 2/3 caught (boundary survivor above), live run (b)–(f) PASS, (a) FAIL (placeholder), (g) not run (closed-UI state not reachable: window.hideAll keeps UI; needs tray "Close windows" + a command path).
- Re-run QA: per .claude/skill-bindings/qa.md; QA briefs used in this session are reproducible from .review/s25-code/*.

## Failed approaches (do-not)
- Multi-window draft contract kept producing must-level edge cases each review round → hold 23 (pattern). Don't code drafts until decided; while held, closing a slot drops unsaved edits.
- focusReport dedupe cache: three rounds of different defects → removed; every pointer-down / focus entry reports.
- QA fingerprint: staging with a list containing git "warning:" lines silently stages nothing.
- A QA once failed on a full I: drive — check df before lanes/mutation.

## Resume command
`git -C I:/Engram/apps/engram-dashboard-wt1 log --oneline -12 && git -C I:/Engram/apps/engram-dashboard-wt1 status --short | grep -v 'src-tauri/bindings/'`

## Decisions
User:
- 「쭉쭉 진행해. 나 자러감. 결정은 다 됐고 구현단계임」 (12-10 night) · 「쭉쭉 진행해.」 (12-10 afternoon) — proceed autonomously; questions in the report.
- Editable built-in (요지 from the 12-09 handoff) — server part deferred until the folder-layout fork (hold 11) closes.
- Built-in mount rename: 「ㅇㅇ 폴더는 빌트인으로 바꾸는데」 (ADR-0489).
Main (under that delegation):
- Launch-notice popup 12 s, timer held on hover/focus, × and Esc (VS Code warning timeout; Radix) — research docs/research/launch-notice-timing-and-keep-both-suffix-2026-12-10.md.
- Restore keeps "name (2)" (code already); agent duplicate "(1)" is a separate domain.
- Re-audit set drawn in spec-brief.html treated as decided (user reviewed all figures).
- Order 11a → 11 → 12a → 13; 12a split in two pieces.
- MountStatusRow.writable: false for the built-in, true for user mounts.
- 7de4f5dd committed as a labelled local snapshot despite the codex-lane failure.
- agent.spawn kept out of BusCommands until 13 ④ (its bus reply records notices as delivered); launch logs carry codes and counts only (no messages / paths).
- slot.focusLast takes number / agent (one argument per word kind); show commands switch tab and raise the window, refuse with no change when no UI (ADR-0447).
- View state budget 512 KiB, 512 paths per list.
Open — ask the user:
- TRD §2-4 holds: 11 (built-in original vs editable copy layout), 12/15/20 (new-agent preset storage and precedence), 16 (hidden-confirm ids location), 18 (Settings tab), 19/21 (drafts, under 23), 22 (open allowlist), 23 (multi-window drafts: keep vs restrict to the opening window).
- T-211 (setter vs delete confirmation; create_and_start retry budget) — accept or close each case.
- 7de4f5dd QA status (re-run the codex lane or accept).
- QA observations not compared with baseline: a start with a missing working folder was not refused; a broken-YAML preset started with missing-item-skipped.
- ADR-0490/0492/0493 rejected alternatives graded weak (narrative only).
- Unfixed 권장 left in this session: last_refusal from a library-only refusal overwrites kept launch-only rows (minor, 02115b9d review batched); `agent.spawnInto` counts as a screen launch for last_refusal.
- spec-brief.html cleanup pass not done. Test sessions left by QA lanes in ~/.codex and ~/.claude/projects (user's call to delete).

## References
- docs/process/S25-preset-library/trd.md §1-7..§1-11a, §2-4 (holds), §5-4 (steps 11 Implemented, 11a, 12a, 13 + step-11 hand-over); prd.md §5-3 SD1–SD46; screen-decisions-log.md.
- ADR-0489..0494; docs/tracking.md T-56, T-208..T-211.
- .review/ (git-excluded): s25-trd/* (TRD review verdicts), s25-code/* (extracts trd-11.md, trd-11a(-b).md, trd-12a.md, per-piece findings and codex verdicts). Note trd-12a.md's §1-9/§1-7 sections are empty — read them from trd.md.

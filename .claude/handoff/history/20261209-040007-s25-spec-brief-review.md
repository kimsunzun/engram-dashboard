# Handoff: S25 library screen — spec-brief UI review in progress (figures 1–6 reviewed, 7–12 left); PRD/TRD not yet synced with the 12-06..09 decisions

## Know first
- **Branch `v0.5.0/feat/library-screen` is local only — never pushed.** 36 commits ahead of origin/master, 216 behind (master moved a lot). Merge or rebase origin/master before any code work.
- The work is still the **design-review stage** (CLAUDE.md order: user decision → TRD → user decision → code). No code written. The user is reviewing `docs/process/S25-preset-library/spec-brief.html` figure by figure.
- **User standard (repeated, firm):** every user-visible UI behaviour must be backed by an industry convention found in **source code or official docs**, researched **in one batch before showing**; memory is not evidence. Answer UI questions from `docs/research/` first; if a point is unresearched, research it (source-first) before recommending — never propose from memory. Also: talk with prior knowledge loaded; short answers; draw (ASCII/HTML) when asked "어떻게".
- **Mocks show only real UI** (no explanation text inside mocks; explanations in numbered callouts). Design page = consolidated current design, no change history.
- The decisions of this review are in `docs/process/S25-preset-library/screen-decisions-log.md` (each with the user's words). **PRD/TRD are synced only up to the 12-05 OD1–OD11 fold** (commit 1a5ae62b + a few edits); everything dated 12-06..09 in the log is in the HTML but NOT in prd.md/trd.md.
- wt3 (`v0.5.0/feat/agent-harness-plugins`, S52, not merged) changes what S25 shows: backend → harness (ADR-0448: preset key `harness:`, `preset.setHarness`), harness ids from `harness.list` (ADR-0441), shared bottom-right background-work popup (ADR-0452, T-164). S25 edition 2 depends on ADR-0452.

## One-line state · next first action
Reviewing spec-brief: figures 1–6 discussed and updated; the user was looking at the relink popover (figure 5 scene) when stopping. **Next:** (1) apply the two pending HTML edits below, (2) reopen the HTML and continue the review from figure 7 (block window) onward, (3) after the review ends, sync PRD/TRD with the decisions log in one pass (delegate), then TRD review → user decision → code.
Pending HTML edits (decided, not drawn yet): selection/focus row states per industry default (subtle fill for selection, 1px outline for keyboard focus, faint hover — VS Code listWidget.ts) across figures; a small scene for the hover-revealed "All ▾" harness chip on an unrestricted row.

## Repo state (measured 2026-12-09 04:00)
- Worktree I:/Engram/apps/engram-dashboard-wt1, branch `v0.5.0/feat/library-screen`, HEAD `316954e0` (+ this handoff commit), no upstream, 36 ahead / 216 behind origin/master.
- Uncommitted of ours: none. Untracked: `.claude/explain/` (old files not ours + `2026-12-09-selection-focus-states.html`, a throwaway comparison page — keep or drop). `src-tauri/bindings/*.ts` line-ending noise is not ours.
- Engram repo (I:/Engram, local only): feedback rows committed to `core/claude-global-shared/skills/engram-explain/feedback.md` (12-06, 12-08, 12-09).
- Old branch `v0.5.0/feat/structure-viewer` has an unpushed handoff commit fb2e4164 (branch already merged) — harmless.

## Verification state
- Docs only this session (PRD, TRD, tracking, research, spec-brief.html). No build, no tests. Every HTML change was checked by headless Edge screenshots (worker + main spot checks).
- Not verified: anything Unreal-specific (Epic docs returned empty); block window as a separate OS window (unmeasured, TRD says so); "8 rows" picker height is arithmetic from react-select 300px.
- Re-check command: open `docs/process/S25-preset-library/spec-brief.html`; screenshot: `"C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe" --headless=new --disable-gpu --hide-scrollbars --virtual-time-budget=5000 --window-size=1100,30000 --screenshot=<png> file:///<path>`.

## Failed approaches (do-not)
- Applying convention findings whose evidence was memory/미확인 (first 37-item batch) → the user had to re-ask item by item. Only source- or doc-quoted findings go into drawings.
- A one-item "…" menu holding Revert; "will be skipped" badge; "common" chips on every row; listing all user presets in a dropdown; Built-in/Library group headers in the settings picker — all rejected after research.
- Naming the shipped original and the user copy `builtin` vs `built-in` (made-up hyphen distinction) — rejected; Orca `resources` layout disliked by the user; embedding originals in the exe disliked. **Folder layout/naming of the built-in original vs editable copy is still OPEN** (research: `docs/research/default-content-folder-naming-2026-12-08.md`, `builtin-original-and-user-copy-layout-2026-12-07.md`).
- GitHub code search hits rate limits — workers should sparse-clone (clones under the session scratchpad, gone next session) or use raw.githubusercontent.com.

## Resume command
`git -C I:/Engram/apps/engram-dashboard-wt1 log --oneline -12 && start docs/process/S25-preset-library/spec-brief.html`

## Decisions
User (full lines with words: `screen-decisions-log.md`; key ones):
- OD1–OD11 closed 12-05 (⚠ warning category; built-in shown; mounts on screen; English new names; no screen toggle — plugin-shaped, align with S52; graph links both ways; no folder watching; row ⟳ + ADR-0452 popup; Presets… only for agents taking presets; ask on reference-breaking delete listing all referrers; default row plain).
- Built-in mount renamed engram → `built-in`, unlocked/editable, set apart by its own icon (no separator after re-audit), update keeps user-edited files (Orca-style hash compare; T-84 condition), "Restore default"/"Restore deleted defaults"; Copy button removed.
- Mount Remove: short confirm for healthy mounts; ⚠ mounts removed at once. Mount state label "(missing)" etc. + tooltip.
- New ▸ adds "New hooks.json" (not on mount rows). Settings "Preset attached to new agents": label "Default (built-in)", popup None · Default + search for user presets (no full list), select closes, ~8 rows + scroll, 100 rendered, description "Attached automatically to every new agent…".
- Graph header button kept (slot has nothing to right-click) + right-click entries.
- Preset editor: [↶][↷][Save] (Grafana order), no Revert button; drafts never prompt (switch preset, close slot, quit — tray app); unsaved overview: small dot on slot tab, "N unsaved ▾" in tree header with Save All / Discard All; ⚠ explained by tooltip.
- Harness targeting: multi-select include list (preset `harness:` becomes a list — server change, unshipped format), chip only on restricted rows, chip click → checkbox popover with "All harnesses", hover/focus reveals faint "All ▾"; word "harness".
- Row states: industry default (VS Code). Search results replace the list; Refs kept; plain empty states. Agent tree: keep current design; improvement topic later (T-170).
- Tracking added: T-168 slot menus tuning, T-169 Rust clock traits, T-170 agent tree improvement.
Main: convention batch + re-audit applied to the HTML (titles "<content> - <agent> - Engram", flat trash, restore auto-rename "(2)", "Delete anyway" with Cancel default, header icon buttons Add folder/Refresh, nested preset severity mark, relink header "Replace X with…"); shared search-picker component for add / relink / settings; save-model research files written.
Open: built-in original vs copy folder layout/naming; restore suffix "(2)" vs ADR-0386 "(1)" (worker flagged); PRD/TRD sync; review of figures 7–12 not finished; TRD steps 11/12a/13 still "Re-review needed".

## References
- `docs/process/S25-preset-library/spec-brief.html` (the page under review), `screen-decisions-log.md`, `prd.md` §5-3, `trd.md` §1-9 · §1-10 · §5-4.
- Research (this review): `docs/research/s25-ui-conventions-*-2026-12-08.md`, `s25-reaudit-*-2026-12-09.md`, plus picker/default/builtin/remove/save files dated 2026-12-05..09.
- wt3: `../engram-dashboard-wt3/docs/process/S52-agent-harness-plugins/` (trd-harness-id.md), ADR-0441, 0448, 0452 on branch `v0.5.0/feat/agent-harness-plugins`.

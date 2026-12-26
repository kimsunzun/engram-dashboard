# S74 — human docs folder and docs layout

People get one folder, `docs/human/` — picture pages in English and Korean that show structure and flow only. Everything else under `docs/` is agent-facing: facts come from the code, documents are the map that saves scanning folders, plus what the code cannot say (why, rules, research). Folders are named after what they hold.

- Canonical ADR: ADR-0545.
- Research: `docs/research/human-docs-folder-naming-2026-12-24.md` · `docs/research/docs-folder-naming-2026-12-25.md`.
- Tracking: T-216 (the rest of the doc cleanup).
- Pages the user steered by: `.claude/explain/2026-12-24-docs-structure.html` (its "how much structure goes where" figure is wrong — pictures are drawn from the code, not from `architecture.md`) · `.claude/explain/2026-12-25-claude-reading-flow.html`.

## Done

- `docs/human/` with `index.html`, `architecture.html` (redrawn from the code 2026-12-27) and `tray-daemon.html`.
- `conventions/` (rules out of `reference/`, with an index) · `workflow/` (was `handbook/`) · `research/README.md` index · `docs/README.md` regrouped · reviews get the UI rules.
- `docs/reference/` is gone (2026-12-27): `docs/architecture.md` is an outline, the agent CLI capability table is back in `research/`, and the detail of the old document and of the five `structure/` documents stands in code comments. 842 claims were checked against the code; 34 were stale in the documents, no regression found. Found on the way: T-304 (possible defect in the peer link), T-305, T-306.

## Left, in order

1. Ask first: a `docs/human/` page with the user's open decisions (41 rows of `tracking.md`) and hand checks (142 rows of `unverified-tests.md`), English and Korean.
2. Ask first: `process/` → `specs/` (hundreds of path mentions; other branches open) · 28 ADRs still Proposed, 27 of them the preset library · `refactoring/` into `research/` (the user split it off on 2026-08-23) · 42 tracked files in `_wip/` · trimming `tracking.md`.
3. More picture pages, once the user is content with the tray page: windows and layout · presets and library · running agents · mail and commands · PC link · keyboard shortcuts.

## TRDs

- none — documentation only

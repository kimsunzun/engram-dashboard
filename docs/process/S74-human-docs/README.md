# S74 — human docs folder and docs layout

People get one folder, `docs/human/` — picture pages in English and Korean that show structure and flow only. Everything else under `docs/` is agent-facing: facts come from the code, documents are the map that saves scanning folders, plus what the code cannot say (why, rules, research). Folders are named after what they hold.

- Canonical ADR: ADR-0545.
- Research: `docs/research/human-docs-folder-naming-2026-12-24.md` · `docs/research/docs-folder-naming-2026-12-25.md`.
- Tracking: T-216 (the rest of the doc cleanup).
- Pages the user steered by: `.claude/explain/2026-12-24-docs-structure.html` (its "how much structure goes where" figure is wrong — pictures are drawn from the code, not from `architecture.md`) · `.claude/explain/2026-12-25-claude-reading-flow.html`.

## Done

- `docs/human/` with `index.html`, `architecture.html` (moved, wrong lifetime lines fixed, not redrawn) and `tray-daemon.html`.
- `conventions/` (rules out of `reference/`, with an index) · `workflow/` (was `handbook/`) · `research/README.md` index · `docs/README.md` regrouped · reviews get the UI rules.

## Left, in order

1. `docs/reference/` goes away: `architecture.md` → `docs/architecture.md` · `backend-capabilities.md` back to `docs/research/`, named in its index as a living table. Record it in ADR-0545, which still keeps `reference/`.
2. Shrink `architecture.md` to an outline: processes and modules and what each does, how they connect, which folder to open for what. A detail or invariant leaves only after its comment at the code is confirmed or written. The five `structure/` documents are folded and deleted in the same pass.
3. Redraw `docs/human/architecture.html` from the code and set its `drawn-` lines to the code paths.
4. Ask first: a `docs/human/` page with the user's open decisions (41 rows of `tracking.md`) and hand checks (142 rows of `unverified-tests.md`), English and Korean.
5. Ask first: `process/` → `specs/` (hundreds of path mentions; other branches open) · 28 ADRs still Proposed, 27 of them the preset library · `refactoring/` into `research/` (the user split it off on 2026-08-23) · 42 tracked files in `_wip/` · trimming `tracking.md`.
6. More picture pages, once the user is content with the tray page: windows and layout · presets and library · running agents · mail and commands · PC link · keyboard shortcuts.

## TRDs

- none — documentation only

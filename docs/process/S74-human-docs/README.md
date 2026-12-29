# S74 — human docs folder and docs layout

People get one folder, `docs/human/` — picture pages in English and Korean that show structure and flow only. Everything else under `docs/` is agent-facing: facts come from the code, documents are the map that saves scanning folders, plus what the code cannot say (why, rules, research). Folders are named after what they hold.

- Canonical ADR: ADR-0545.
- Research: `docs/research/human-docs-folder-naming-2026-12-24.md` · `docs/research/docs-folder-naming-2026-12-25.md`.
- Tracking: T-216 (the rest of the doc cleanup).
- Pages the user steered by: `docs-structure.html` (its "how much structure goes where" figure is wrong — pictures are drawn from the code, not from `architecture.md`) · `claude-reading-flow.html`.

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

## How it was decided

The pages shown on the way, oldest first (Korean). They show what was thought at that time, not how the app is now.

- **A rough picture of the app before hand tests** (2026-12-24) - [architecture-overview.html](architecture-overview.html)
  - Problem: a rough picture of the app before a round of hand tests: 「우리 구조부터 html로 보자.」
  - Shown: one structure, no alternatives: the three kinds of process, the paths of input, output and commands, the code modules, and which part each group of tests covers.
  - Outcome: not the picture the user needed: 「야 왠 아키텍트 오버뷰? 지금 iroh 붙인거 관련해서 테스트 하려는거 아냐?」 A page on the PC link was wanted instead; the S37 README lists one, structure.html (2026-12-25). No decision rests on this page. The kept overview for people is docs/human/architecture.html, redrawn from the code on 2026-12-27.
- **What people read and what agents read** (2026-12-24, redrawn 2026-12-25) - [docs-structure.html](docs-structure.html)
  - Problem: about 1,050 documents, nearly all written for agents; the user wanted what people read kept apart: 「인간이 보는건 그림이 대부분이어서 이미지로 샥 훓어볼수 있는 느낌?」
  - Shown: one proposed folder layout, redrawn as it was discussed. No alternatives side by side.
  - Changed on the way: "guide" was rejected as a folder name (「guide 라고 하면 햇깔리잖아.」); "handbook" became "workflow"; "reference" was dropped because the name said nothing (「현재 짬뽕해서 넣었는데 뭔가 의미가 있음?」). One figure is wrong: pictures are drawn from the code, not from architecture.md.
  - Outcome: docs/human/ for people, everything else for agents, folders named after what they hold: ADR-0545. docs/reference/ was gone by 2026-12-27.
- **Which documents an agent reads, and when** (2026-12-25) - [claude-reading-flow.html](claude-reading-flow.html)
  - Problem: which documents does the agent read at the start, and which later? 「클로드가 읽는 흐름도? 같은거 해줄 수 있음?」
  - Shown: one structure, no alternatives: rules load by themselves, everything else is opened when the task needs it, and separate workers read only their own rules and brief.
  - Outcome: the user accepted the direction (「ㅇㅇ 이대로 쭉진행하면 될것같은데」) and the cleanup went on: architecture.md became an outline for finding the right folder. Held in ADR-0545, decision 8; the S74 README names the page as one the user steered by.

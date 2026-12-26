# ADR-0545: People read docs/human and everything else under docs stays agent-facing

- Status: Accepted (2026-12-24, basis: user decision 2026-12-24)
- Related: Amends ADR-0435 (decision 1 path docs/reference/architecture.html) · ADR-0034 (document architecture) · S74 (`docs/process/S74-human-docs/`) · `docs/research/human-docs-folder-naming-2026-12-24.md` · `docs/research/docs-folder-naming-2026-12-25.md` · `docs/research/living-reference-dual-audience-structure-2026-11-14.md` · Amends ADR-0197 (per-topic docs in reference/structure)

## Context
`docs/` holds about 1,050 files, nearly all dense English markdown that agents read. The user reads pictures: 「인간이 보는건 그림이 대부분이어서 이미지로 샥 훓어볼수 있는 느낌?」. The only maintained page for people was `docs/reference/architecture.html`; 31 more HTML pages lay in the work folders with no list.

## Decision
1. **`docs/human/` is the one folder for people.** `index.html` is its first screen (picture cards), with one page per topic. Everything else under `docs/` is agent-facing and stays where it is.
2. **A page shows structure and flow only** — figures first, a short table at most. No detail, history or rationale (user: 「자세하게는 필요없고 그냥 구조 흐름? 정도만」).
3. **Every page is in English and Korean with a switch at the top**, English by default, the choice kept. Both languages sit side by side in one file (user: 「사람용은 영어 한글 둘다 되게 하고(토글)」). Task pages in `docs/process/<task>/` stay Korean only.
4. **Agents write these pages and never use them as a source.** They are drawn from the code; the architecture document only tells where to look and the ADRs why (user 2026-12-25: 「사람 보는거 만들때는 코드 보고 만드는거 아님?」). They may lag behind the code.
5. **A page is redrawn when the user asks**, not with every code change. It names the commit and paths it was drawn from (`drawn-at` · `drawn-from`), and `node scripts/human-docs-stale.mjs` lists the pages whose sources changed since.
6. **The overview page moves to `docs/human/architecture.html`.** GitHub Pages still publishes that one page only, at the same address (ADR-0435).
7. **The 31 pages from past work stay in their folders**; `docs/human/index.html` lists them as records of their time.
8. **Agent-facing folders are named after what they hold** (2026-12-25): `conventions/` = shared rules, split out of `reference/`; `workflow/` = how work is done, formerly `handbook/`; `reference/` goes away (2026-12-27): `architecture.md` lies directly under `docs/`, the capability table of the agent CLIs is back in `research/`, and the per-topic `structure/` docs were folded into code comments and deleted. `architecture.md` is an outline — processes, connections, which folder to open, and a one-line index of the invariants whose full text stands at the code (user: 「결국 아키텍처는 너가 볼거니깐 그냥 흐름만 알수 있도록.」). `conventions/README.md` says which rule file to read for what is being touched.

## Rejected alternatives
- `docs/guide/` — "guide" usually names a how-to manual and does not say who reads it (Vite `docs/guide/`); rejected directly by the user (「guide 라고 하면 햇깔리잖아」).
- `docs/for-humans/` — states the reader most plainly, but only very small repositories use it (8 stars or fewer), and it is wordier than its neighbours. weak
- `human-docs/` at the repository root — the most used precedent found (whitecircle/halo, with `agent-docs/` beside it), but it puts documents in a second place outside `docs/`. weak
- Gathering the agent-facing folders under one such as `docs/ai/` — 543 files in `docs/` and 31 outside point at the record folders by path (measured 2026-12-24); all would need fixing, with no gain for agents.
- Keeping the shared rules in `reference/` and the procedures in `handbook/` — the user questioned both names (「내말은 레퍼런스가 맞냐는거지? 공용룰인데?」 · 「일하는 절차가 핸드북이 맞다고 생각해?」); `docs/research/docs-folder-naming-2026-12-25.md`.
- Keeping `reference/` for the structure of the code only, or an `architecture/` folder — what was left was one map, one table of outside facts and five documents due for deletion; the user questioned both (「현재 짬뽕해서 넣었는데 뭔가 의미가 있음?」 · 「근데 폴더까지 필요한거임?」).
- An agent-facing md beside every page, as its source — per-topic structure docs were dropped by the user decision of 2026-12-02 (commit 3fafbb3b), because rules written at the code were kept and rules written elsewhere were missed.

## Rationale
Naming a docs folder after its reader is established (GitLab `doc/user/`, CPython `InternalDocs/`), and repositories that keep human and agent docs apart use `human` or a variant of it (EmpiricaAI/empirica `docs/human/`); no standard name was found. The commit stored in a page follows MDN's `l10n.sourceCommit` and OpenTelemetry's `default_lang_commit`.

## Consequences / invariants
- The folder name does not keep agents out; the rule in `CLAUDE.md` 「Language」 and `docs/README.md` does.
- `.github/workflows/pages.yml` copies `docs/human/architecture.html`. That page keeps its own styles and script, because it is published without `human.css` · `human.js`.
- A new page needs a card in `docs/human/index.html` and its two `drawn-` lines.

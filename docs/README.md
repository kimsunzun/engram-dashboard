# Engram Dashboard — Docs Index

A native dashboard that manages AI agents (Claude Code · Codex) on one screen.
Tauri v2 + React + xterm.js (frontend) / Rust + portable-pty (backend).

> **Read this file first before doing any documentation work.** It lists which documents exist and where new content goes.

## For people

**Open [`human/index.html`](human/index.html)** — picture pages of the structure and the flows, English with a Korean switch. Everything else in `docs/` is written for agents.

Agents write `human/` pages and **never use them as a source** — they may lag behind the code (ADR-0545). For the same facts read `architecture.md`, the ADRs and the code.

- Draw or redraw a page only when the user asks. `node scripts/human-docs-stale.mjs` lists the pages whose sources changed since they were drawn.
- Draw from the code; `architecture.md` only tells where to look, and the ADRs why. A page drawn from a document alone copies its mistakes.
- Figures first: structure and flow only, no detail or history. English and Korean side by side in one file, with the shared `human.css` · `human.js`.
- A new page needs a card in `human/index.html` and its `drawn-at` · `drawn-from` lines.

## Reading order for agents

This is **jump-style consumption**, not a read-through — narrow down to the area you are touching and read only what you need.

1. `../CLAUDE.md` — development order · branch/commit · design principles · modules (always loaded).
2. This file — which documents exist and where new content goes.
3. `architecture.md` — modules · connection map · runtime invariants, when you need the big picture.
4. The area you are touching — search the `decisions/README.md` index for it (`rg -i "<word>"`; it is about 160 KB, do not open it whole) + the `// ADR-NNNN` anchors in code (`rg "ADR-"`). Why it is so = the ADR (decision + rejected alternatives).
5. What was already looked into — the `research/README.md` index.
6. When/what — git log (`S<n>:` commit titles) + each work folder's `README.md`.

## What exists

### Structure now — edited together with the code

| Folder/file | What it is |
|---|---|
| `architecture.md` | The map: processes, crates, how they connect, which folder to open, and an index of the runtime invariants. No per-topic docs beside it — a promise other code relies on is written as a comment right above the code that would break it (`../.claude/skill-bindings/implement.md` 「Reference」). |

### Conventions — rules to follow

| Folder/file | What it is |
|---|---|
| `conventions/` | The shared rules: UI, dialogs, failure messages, logs, agent commands, debugging. **`conventions/README.md` says which file to read for what you are touching.** |

### Workflow — how work is done here

| Folder/file | What it is |
|---|---|
| `workflow/` | `branch-commit.md` (getting `S<n>` · integration procedure) · `testing-strategy.md` (test layers and where a new test goes) · `android.md` (building, starting and looking inside the Android app) · `documentation-system.md` (development flow ↔ documents · invariants · automation map). |

### To do — removed when done

| File | What it is |
|---|---|
| `tracking.md` | Open deferred items (T-). The "re-introduction point" is the trigger. When one is resolved, remove it, and if anything points to its number, move it to `tracking-archive.md` as one line. |
| `tracking-archive.md` | Only those resolved items that other documents or code point to by number, one line each. Full text = git history. |
| `unverified-tests.md` | The user's checklist — checks a change needed but that could not be run yet (a human click, a real desktop, two PCs, a second account, elevation) — run them together later. A row that passes moves to its Done section as one line. |

### Research — kept as evidence, reused

| Folder | What it is |
|---|---|
| `research/` | What was found out: practice surveys, comparisons, measurements. **Index = `research/README.md` — look there before researching again.** A report is a record of its date; when the facts move, write a new one. Two files are living instead: `backend-capabilities-2026-09-21.md` (what the agent CLIs we attach give us — fill in its row before attaching a feature) and `reference-implementations.md` (peer projects). |
| `refactoring/` | The same for refactoring — measured boundaries for splitting/merging, structural-debt measurements, plans and order. Kept apart so it can be skimmed in one place (user remark 2026-08-23). List = that folder's `README.md`. |

### Records — added to, not rewritten

| Folder/file | What it is |
|---|---|
| `decisions/` | "Why we decided this way" — decisions + rejected alternatives (ADRs). |
| `process/SN-name/` | "How we have built it" — one folder per topic, frozen when the topic is implemented. The real list is `ls docs/process/`. *Do not copy the list here by hand — a copy drifts (rot).* |
| `qa/` | The QA list (`index.html` + `rows.js`) — links to the test result pages in `process/`, which the user checks off. Built by the engram-qa skill's `result-list.mjs`; do not edit it by hand. |
| `process/step-log.md` | **Frozen** old timeline — no new entries. Read it only for history before the freeze. |

## Where new content goes

- You made a design **decision** (+ discarded alternatives) → an ADR in `decisions/` (read the related ADRs before working)
- Something to handle **later**, not now, or an open question → `tracking.md` (T-/D-)
- A **page shown to the user** on the way (explanation, figure, mock) → the work folder; it needs no link
- **What was done, when** → the commit message (`S<n>:` title) + the work folder's `README.md` TRD status line
- **Research** before a step starts → `research/`, plus its line in `research/README.md`
- **Refactoring** boundary measurements · structural-debt measurements · plans → `refactoring/` (not a decision — if you decide, record it in `decisions/` and link from there. 「나중에 다룬다」 (handle later) goes to `tracking.md` as a T-)
- A **shared rule** → `conventions/`, with a line in its `README.md` · **current structure** → `architecture.md` · a **work procedure** → `workflow/` (all edited in place; the *why* is an ADR)
- A **picture for people** → `human/`, only when the user asks for it (rules in 「For people」 above)
- Starting a new feature **design** → a new folder `process/SN-name/` (read the related `research/` and ADRs first)

**★ No orphans:** when you create a new document, link it from at least one of the paths above, `tracking.md`, or a code anchor (`// see …`). If you do not, the next session cannot find it.

## Progress status

Do not maintain this in duplicate in this file (to prevent rot). Single sources:
- **When/what (timeline):** git log (`S<n>:` commit titles) + each work folder's `README.md` (one status line per TRD)
- **Why (decisions, rejected alternatives):** `decisions/`
- **Deferred (T-/D-):** `tracking.md`

## Moved folders

Records keep the paths of their time. `docs/handbook/` is now `docs/workflow/` · `docs/testing-strategy.md` is `docs/workflow/testing-strategy.md` · the `*-conventions.md` files and `ui-rules.md` moved from `docs/reference/` to `docs/conventions/` (all 2026-12-25) · `docs/reference/architecture.md` is `docs/architecture.md`; `docs/reference/structure/` was folded into code comments and deleted (2026-12-27).

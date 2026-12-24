# Engram Dashboard — Docs Index

A native dashboard that manages Claude agents on one screen.
Tauri v2 + React + xterm.js (frontend) / Rust + portable-pty (backend).

> **Read this file first before doing any documentation work.** It lists which documents exist and where new content goes.

## If you are new — reading order

This is **jump-style consumption**, not a read-through — narrow down to the area you are touching and read only what you need.

> **If you need the big picture first** → humans: `reference/architecture.html` (overview page, English with a Korean switch) · agents: `reference/architecture.md` (modules · connection map · runtime invariants).

1. `../CLAUDE.md` — development order · branch/commit · design principles · modules (always loaded).
2. This `docs/README.md` — the hub for status and structure.
3. Narrow down the area you are touching — the `decisions/README.md` index + the `// ADR-NNNN` anchors in code (`rg "ADR-"`).
4. Why → `decisions/` — ADRs (decision + rejected alternatives).
5. When/what → git log (`S<n>:` commit titles) + each work folder's `README.md` (one status line per TRD) — the timeline. `process/step-log.md` is frozen (old history only).
6. Evidence → `research/` — prior research.
7. Canon/conventions → `reference/` — the code-synchronized canon.

## Document kinds

| Folder/file | What it is |
|---|---|
| `process/SN-name/` | "How we have built it" — **a folder is a step** (self-evident from the name alone). The real list is `ls docs/process/`, the flow is git log (`S<n>:` commit titles) + each folder's `README.md`. *Do not copy the step list here by hand — a copy drifts (rot).* |
| `process/step-log.md` | **Frozen** old timeline — no new entries. Read it only for history before the freeze. |
| `decisions/` | "Why we decided this way" — decisions + rejected alternatives (ADRs). Accumulates permanently. |
| `tracking.md` | Open deferred items (T-). The "re-introduction point" is the trigger. When one is resolved, remove it, and if anything points to its number, move it to `tracking-archive.md` as one line. |
| `tracking-archive.md` | Only those items resolved or closed in `tracking.md` that other documents or code point to by number, one line each. Full text = git history. |
| `unverified-tests.md` | The user's checklist — checks a change needed but that could not be run yet (a human click, a real desktop, two PCs, a second account, elevation) — run them together later; a passed row moves to its Done section. |
| `research/` | Prior research before a step starts (investigation, comparison, open questions). |
| `refactoring/` | Refactoring material — **measured boundaries** for splitting/merging, structural-debt measurements, plans and order. **Split out of `research/` so it can be skimmed in one place** (user remark 2026-08-23: it gets buried in the research pile and cannot be found). Browsing surface and boundary rules = that folder's `README.md`. |
| `reference/` | Code-synchronized canon (edited in place): `architecture.md` (cross-crate wiring and runtime invariants) plus the convention docs (`logging-conventions.md` · `llm-command-conventions.md` · `debugging-conventions.md` · `failure-reporting-conventions.md` — how a failure is surfaced, by who initiated the action · `ui-conventions.md` — researched UI conventions with sources · `ui-rules.md` — the UI rules Engram settled, and where they depart from convention). No per-topic structure docs — a promise other code relies on is written as a comment right above the code that would break it (`../.claude/skill-bindings/implement.md` 「레퍼런스」). |
| `reference/architecture.html` | The human overview page of the module map (English by default, Korean by the switch at the top), drawn from `reference/architecture.md` and redrawn on request. The md is canonical. |
| `handbook/` | **System manuals** for documents and process. `documentation-system.md` (development flow ↔ document mapping · invariants · automation map) · `branch-commit.md` (getting `S<n>` at topic start · integration procedure). The big picture of "where and why the documents are placed". |

## Where new content goes

- You made a design **decision** (+ discarded alternatives) → an ADR in `decisions/` (read the related ADRs before working)
- Something to handle **later**, not now, or an open question → `tracking.md` (T-/D-)
- **What was done, when** → the commit message (`S<n>:` title) + the work folder's `README.md` TRD status line
- **Research** before a step starts → `research/`
- **Refactoring** boundary measurements · structural-debt measurements · plans → `refactoring/` (not a decision — if you decide, record it in `decisions/` and link from there. 「나중에 다룬다」 (handle later) goes to `tracking.md` as a T-)
- **Canon (evolving canon)** synchronized with code → `reference/` (edited in place, not an ADR — if an ADR is the *why*, canon is the *practice convention*)
- Starting a new feature **design** → a new folder `process/SN-name/` (read the related `research/` and ADRs first)

**★ No orphans:** when you create a new document, link it from at least one of the paths above, `tracking.md`, or a code anchor (`// see …`). If you do not, the next session cannot find it.

## Progress status

Do not maintain this in duplicate in this file (to prevent rot). Single sources:
- **When/what (timeline):** git log (`S<n>:` commit titles) + each work folder's `README.md` (one status line per TRD)
- **Why (decisions, rejected alternatives):** `decisions/`
- **Deferred (T-/D-):** `tracking.md`

# Engram Documentation System (documentation-system)

- Status: **living** (git is the history — no change-history section inside the file) · Update: whoever touches it, boy-scout
- This document = a map of "**where and how the engram documents fit into the development flow**". Before doing document or design work, read `../README.md` (the hub) and this document.
- Basis: `../research/documentation-architecture-research-2026-06-24.md` (industry practice survey).

## 1. The development flow is the spine

The **definition** of the whole development flow is in `../../CLAUDE.md` "Development order" and the `/engram-implement` skill (PRD→TRD→review→coding→code review→QA→commit). **It is not rewritten here (SSoT).** This document is a *layer that puts documents on top of* that flow.

## 2. By stage — output documents · gates · records

| Stage | Output documents | Verification gate | Record |
|---|---|---|---|
| **Research** | `research/` report (+`status:`) | cross-verification inside research | commit message |
| **Decision (PRD)** | PRD (`process/S<n>-<슬러그>/prd.md`) + **ADR** (why + rejected alternatives) | user approval | commit message + `/engram-adr` |
| **Design (TRD)** | TRD (`process/S<n>-<슬러그>/trd.md`) + design ADR | `/engram-review` (PRD+TRD) → user confirmation | commit message + `/engram-adr` |
| **Implementation** | code + tests + `// ADR-` anchors | `/engram-review code` → `/engram-qa` | commit message |

- **An ADR is not dedicated to one stage** — write one whenever a major decision is made (in both PRD and TRD).
- The **commit message** (`S<n>:` title) records *when/what* at every stage, review and QA results included. Timeline = git log + each work folder's `README.md` (one status line per TRD). `process/step-log.md` is frozen.
- **reference** (`reference/`) holds current behavior — a sentence a code change makes wrong is fixed in the same commit as that code.
- **Handoff** (`/engram-handoff`) is a one-off session handover tool — **outside the document architecture, leaves no record.**

## 3. Invariants (keep only these and the rest stays flexible)

- **Code + exploration first** — documents are for doing work, not for keeping records. Write down only what exploring the code cannot recover: why and rejected options (ADR), intent not yet in code, measured external facts, user standards. A promise other code relies on goes in a 1–2 line comment right above the code that would break it, naming the other side (file · symbol · ADR) — a rule that lives only in a document is a missing comment (A/B run 2026-12-02: rules in a comment at the changed place were followed, rules only in another file or an ADR were missed).
- **SSoT** — link, do not copy. Duplication = stale cost.
- **No orphans** — a new document must connect to at least one link in the discovery chain (`README.md` · `tracking.md` · code anchor).
- **soft + hard** — pair documents (intent and reason, soft) with tools (lint/test/CI, hard). Pin invariants down in the hard form too.
- **Lifetime** — immutable and cumulative (ADR) vs living (README · reference, git is the history). Research freezes after the decision as a snapshot of evidence; an orphan research file is linked from the ADR, TRD or `tracking.md` item that used it.
  - Step docs (PRD · TRD) are workspaces. At the step's last commit an `Implemented` line is added and the TRD is frozen for good — its body is not aligned to the code, and later steps do not read it (history only). Decisions later work relies on go to ADR; decisions still open go to `tracking.md`.
  - Reference md is edited in the same commit as the code change that makes a sentence wrong.
  - Folding: applies the first invariant to frozen step docs (PRD · TRD) and research — a durable current-behaviour promise found there goes into that comment; cross-crate wiring and runtime invariants go into `reference/architecture.md`. The source document stays where it is and is not edited (code comments and `tracking.md` cite its sections). Neither copies history or rationale — they link the ADR.
  - Removal: only a one-off working note (coder briefing, request guide, review of a superseded draft) or a superseded draft whose durable content lives in an ADR, the reference or a later document may be deleted — research is evidence and is never removed under this rule. It may go only when nothing points to it except history records: the frozen `process/step-log.md`, `.claude/handoff/` (attachments and history), and mentions in ADRs or frozen TRDs that only record history. A document an ADR or a kept document cites as its basis or source stays. A deletion the user decides (e.g. `todo` — T-37 in `tracking-archive.md`) is allowed regardless; historical mentions of it stay as written. Git history is the archive — no archive folder.
  - Basis: `../research/design-doc-lifecycle-after-implementation-2026-11-13.md` · `../research/living-reference-dual-audience-structure-2026-11-14.md`.

## 4. Automation map (what is automatic, what is manual)

| Node | Tool | Status |
|---|---|---|
| Research | `/engram-research` | ✅ |
| ADR (numbering · two-way links · index · lint) | `/engram-adr` (global skill — scripts built in, binding = `.claude/skill-bindings/adr.md`) | ✅ |
| Stage gate | `/engram-review` (stage argument) · `/engram-qa` | ✅ |
| Timeline (commit titles · work-folder `README.md` status lines) | (manual) | manual |
| Document lint/CI (orphans · links · freshness) | — | later (hard reinforcement) |

The skills (research/implement/review/qa/adr) are already **placed at the output and gate spots** of the flow. The only blank is the timeline (manual).

## 5. Where to put things / what documents exist

Type, placement and "where does new content go" have **`../README.md` as the canonical source** — do not copy-paste them here (SSoT). This document covers only the *flow mapping*; for placement rules see the hub.

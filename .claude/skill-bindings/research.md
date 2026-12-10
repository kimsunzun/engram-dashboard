# research binding — engram-dashboard

Paths are relative to this project's root.

## Existing research (skim before starting, flow §1)

- Directories to skim = `docs/research/` · `docs/refactoring/`.

## Constraint documents (flow §1 · source of design-survey constraint extraction)

For design · technology research, read these before starting.

- `CLAUDE.md` 「Design principles」 · 「Modules」.
- `docs/reference/architecture.md` — module connections · invariants.
- `docs/decisions/README.md` index → related ADRs.
- The PRD · TRD in that task's folder `docs/process/<task>/`.

## Source priority (flow §2)

- Use project-internal documents (ADRs · `CLAUDE.md` · code) as primary sources before the external web.
- Local reference clones = `I:\Engram_Workspace\opensource\`. For per-clone status (checkout location · depth), see that folder's `README.md`. It is outside the repo, so clone then if it is missing.
- Peer list = `docs/research/reference-implementations.md`. When you newly clone one, add a line to that document together with the overlapping problem.

## Output storage (flow §6)

- Save every research result to a file without asking — light summaries too.
- Default path = `docs/research/<topic-slug>-<YYYY-MM-DD>.md`.
- Refactoring boundary measurements · structural-debt measurements = put in `docs/refactoring/` and add a line to that folder's `README.md` list.
- Link a new report from one of: an ADR · the PRD·TRD in `docs/process/<task>/` · `docs/tracking.md`.
- When a decision is made, write that decision in the report's status line.

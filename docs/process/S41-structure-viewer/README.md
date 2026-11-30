# S41 — Reference graph

A read-only slot that draws the whole reference graph — agents → attached presets → nested presets → items (instructions, skills, hooks, settings, folder entries), unused library items included — so the user can see the full skill set while presets are edited through `engram` commands. The LLM reads it with `library.referenceGraph` and drives one viewer with `referenceGraph.show`. First client-stage slot, plugin-shaped (T-109).

- Canonical ADRs: ADR-0426 (library change signal) · ADR-0427 (daemon assembles the graph) · ADR-0428 (slot kind stays a variant until the registry) · ADR-0429 (popups in the window top layer) · ADR-0431 (tooltips clip).
- Tracking: T-140 (open follow-ups), T-109 (plugin-shaped slots).

## Documents

- `prd.md` — approved 2026-11-27.
- `trd.md` — Implemented 2026-11-30.

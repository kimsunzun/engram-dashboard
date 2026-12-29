# S41 — Reference graph

A read-only slot that draws the whole reference graph — agents → attached presets → nested presets → items (instructions, skills, hooks, settings, folder entries), unused library items included — so the user can see the full skill set while presets are edited through `engram` commands. The LLM reads it with `library.referenceGraph` and drives one viewer with `referenceGraph.show`. First client-stage slot, plugin-shaped (T-109).

- Canonical ADRs: ADR-0426 (library change signal) · ADR-0427 (daemon assembles the graph) · ADR-0428 (slot kind stays a variant until the registry) · ADR-0429 (popups in the window top layer) · ADR-0431 (tooltips clip).
- Tracking: T-141 (open follow-ups), T-109 (plugin-shaped slots).

## Documents

- `prd.md` — approved 2026-11-27.
- `trd.md` — Implemented 2026-11-30.

## How it was decided

The pages shown on the way, oldest first (Korean). They show what was thought at that time, not how the app is now.

- **How the reference graph behaves on a click** (2026-11-26) - [mockup.html](mockup.html)
  - Problem: the user wanted the whole set of presets and skills visible at once: 「우리 engram 프리셋 설계하기 위해서는 전체 스킬셋이 한눈에 보여야되잖아」
  - Shown: one graph in three states: everything; click = unrelated parts dimmed; double click = only the connected parts remain.
  - Changed on the way: the "problems only" switch and the depth sliders drawn in it were dropped on 2026-11-27.
  - Outcome: click dims and double click focuses, as drawn (S41 PRD R5, R6); built as the Reference graph, implemented 2026-11-30 (ADR-0426 to ADR-0429). Its colours and dimming were tuned later (ui-rules R46).

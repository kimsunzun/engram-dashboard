# S48 — reference fold

Folding durable knowledge from frozen TRDs and research into `docs/reference/` (`architecture.md` + `structure/<topic>.md`, one topic = one boundary), checked against current code. Input = the S46 document survey. Reviews default to light (`.claude/skill-bindings/review.md`).

## TRDs

- none — docs-only

## How it was decided

The pages shown on the way, oldest first (Korean). They show what was thought at that time, not how the app is now.

- **How documents stay useful after a step is done** (2026-11-14) - [living-reference-structure.html](living-reference-structure.html)
  - Problem: how to keep documents on the current structure useful to both agents and the user, while the design papers of a finished step stay frozen.
  - Shown: one proposed structure: per topic an English text for agents paired with a Korean page for the user, and a table of which document is created, changed or frozen at each stage. (The research report behind it compares four ways of pairing.)
  - Outcome: partly kept, then replaced. The rule that a step's design papers freeze once it is implemented stands (documentation-system.md §3). S48 started folding facts into one file per topic, but on 2026-12-02 moved them into code comments and removed the topic folder. ADR-0545 (2026-12-24) set today's split: docs/human/ for people, everything else for agents, and docs/reference/ is gone. No user reaction to this page was found.

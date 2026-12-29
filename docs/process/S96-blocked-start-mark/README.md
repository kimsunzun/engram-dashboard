# S96 — the mark of a blocked start

A start refused by a preset problem marked its agent with ⊘ until the next successful start, also after the preset was repaired. The daemon recorded the refusal as the agent's last failure, although the roster summary finds the same problem itself on every read. The user called it a bug (2026-12-29).

- Branch: `v0.5.0/fix/blocked-start-mark`, cut from master 55be22c13 on 2026-12-29.
- Tracking: T-340 (8), done; T-374, found by the QA. No PRD or TRD: one rule changes, ADR-0582 states it.
- QA in the app at 0f449d9c0 (debug build): broken, repaired and locked preset files, starts by double click and from the bus, two windows; the mark goes within 0.1 s of the repair, that of another failure stays until a successful start.
- On the way: when a fresh claude takes a letter was measured for T-28 (`docs/research/claude-ready-for-a-letter-2026-12-29.md`). `graph-eink-mocks.html` was drawn for T-340 (4) and not used: the fading stays.

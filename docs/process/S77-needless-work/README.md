# S77 — no work when nothing changed

Three small places do work although nothing changed. Focusing the slot that already has focus publishes the layout and the tabs to every window and writes `state.json`; launching an agent whose profile did not change rewrites `agents.json`; and a replay copies the whole output ring and goes on encoding after the connection has refused a frame. This topic removes that work. What the user sees stays the same.

- In scope (user 2026-12-27 「뻔한건 넣어. 물어볼건 물어보고.」 · 「ㅇㅇ 시작해」): (A) an unchanged focus sends nothing; (B) an unchanged profile is not saved; (C) the replay shares the ring's events and stops at the first refused frame.
- Accepted by the user for (B): when `agents.json` cannot be written, a launch that has nothing to save is no longer refused.
- Finding and evidence: the performance audit of 2026-12-22, #3 · #6 · #12 (`docs/refactoring/performance-audit-2026-12-22.md`, on the S76 branch until that is merged).
- Canonical ADRs: ADR-0066 · ADR-0227 (precedent of an unchanged outcome) · ADR-0307 · ADR-0291 (B amends E3) · ADR-0071 · ADR-0231 · ADR-0079.
- Tracking: none.

## Documents

- No TRD: the behaviour was settled with the user; the rest is internal.

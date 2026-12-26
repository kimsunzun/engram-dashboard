# S76 — the chat view redraws only what changed

In a chat slot every key typed in the input box, and every stream update that is drawn, renders the whole conversation again and parses the markdown of every answer again, so the cost grows with the length of the conversation. This topic makes the conversation skip the redraw while the draft changes, and an answer skip parsing while its text is the same. Look and behavior stay as they are.

- In scope (user 2026-12-27 「ㅇㅇ」): (1) typing does not redraw the conversation; (2) unchanged messages are not parsed again.
- Only if it is still heavy after (1) and (2) are measured: (3) at most one conversation update per animation frame; (4) chats in hidden tabs collect output and draw when shown.
- Measure typing delay in a long conversation before and after.
- Finding and evidence: `../../refactoring/performance-audit-2026-12-22.md` #1 and #2 · `../../refactoring/performance-audit-2026-12-22/perf-C-frontend.md` F1 – F3 · `cross-review.md` claim 1.
- Canonical ADRs to keep: ADR-0145 (the input box is one element that never remounts) · ADR-0242 (scroll follow) · ADR-0373 (language switch reaches memoized parts) · ADR-0044 · 0231 · 0244 (awaiting, queued input, interrupting) · ADR-0505 (`chat.send` handler).
- Tracking: none · related T-148 (frontend module split — the user's decision, not part of this).

## Result (2026-12-27)

(1) and (2) are done. Measured in headless Edge with the production build, median / p95 in ms; an answer is about 1,500 characters with a code block:

| Turns | Key to paint, before | Key to paint, after | Main thread per streamed delta, before | After |
|---|---|---|---|---|
| 20 | 86 / 132 | 7 / 11 | – | – |
| 100 | 402 / 526 | 13 / 23 | 387 / 644 | 39 / 61 |
| 300 | 1062 / 1278 | 31 / 45 | 1082 / 1901 | 78 / 116 |

Typing no longer renders or parses the conversation (0 renders for 12 keys in the live app). A streamed delta still renders every row, without parsing it.

## Documents

- No TRD: no new decision for (1) and (2).

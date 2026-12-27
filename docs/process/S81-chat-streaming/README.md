# S81 — a streamed answer redraws its own row

While an answer streams, every update renders every row of the conversation again. S76 stopped the parsing of unchanged answers; what is left still grows with the length of the conversation: at 300 turns one text delta costs a median of 78 ms of main thread, so about 13 frames a second are drawn. This topic makes a row skip its render while its item is the same. Look and behaviour stay as they are.

- In scope (user 2026-12-27 「그냥 너가 판단했을때 부하 부분이 커서 명확하면 알아서 수정해」).
- Measurements: S76 `README.md`, column "after". Same rig before and after.
- Canonical ADRs: ADR-0050 · 0051 (rail positions) · 0239 (tool groups) · 0241 · 0242 (scroll follow) · 0263 · 0373 (language switch reaches memoized parts).
- Tracking: none.

## Documents

- No TRD: no behaviour changes.

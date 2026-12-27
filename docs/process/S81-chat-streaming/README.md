# S81 — a streamed answer redraws its own row

While an answer streams, every update renders every row of the conversation again. S76 stopped the parsing of unchanged answers; what is left still grows with the length of the conversation: at 300 turns one text delta costs a median of 78 ms of main thread, so about 13 frames a second are drawn. This topic makes a row skip its render while its item is the same. Look and behaviour stay as they are.

- In scope (user 2026-12-27 「그냥 너가 판단했을때 부하 부분이 커서 명확하면 알아서 수정해」).
- Measurements: S76 `README.md`, column "after". Same rig before and after.
- Canonical ADRs: ADR-0050 · 0051 (rail positions) · 0239 (tool groups) · 0241 · 0242 (scroll follow) · 0263 · 0373 (language switch reaches memoized parts).
- Tracking: none.

## Result (2026-12-27)

Rows and tool groups are memoized by item identity. Main thread per delta, median of three alternated runs in headless Edge: 100 turns 27.9 to 19.4 ms, 300 turns 63.3 to 40.0 ms; script at 300 turns about 14 to 6 ms. What still grows with length is style, layout, hit test and paint of the whole list; only drawing fewer rows would remove that, which ADR-0242 set aside.

## Documents

- No TRD: no behaviour changes.

# S83 — a long chat costs the browser less

After S76 and S81 the rest of a key or a streamed delta in a long chat is browser work over the whole conversation. Two causes are certain and cheap to remove. Look and behaviour stay as they are.

- In scope (user 2026-12-27 「그냥 너가 판단했을때 부하 부분이 커서 명확하면 알아서 수정해」):
  1. `@radix-ui/react-scroll-area` 1.2.11 sets the text of its `<style>` element again on every render, so the browser matches styles against the whole document; 1.2.12 memoizes that element.
  2. No chat row is a stacking context, so every paint walks the layers of all rows: `isolation: isolate` on the root of the list.
- Measured at 300 turns before (headless Edge, main thread, medians of three rounds): key 21 – 32 ms, streamed delta 37 – 49 ms. Expected from the trial: key 12 – 16, delta 22 – 30 after (1), less after (2).
- Not in scope, open for the user: skipping the layout of off-screen turns (`content-visibility`), which leaves text out of `innerText`.
- Canonical ADRs: ADR-0053 (the scroll-area seam) · ADR-0242 (scroll follow) · ADR-0050 · 0051.
- Tracking: none.

## Documents

- No TRD: no behaviour changes.

# S84 — terminal output reaches the page in batches

The console hands a program's output over one line at a time, and each line travels to the page as a message of its own: one Channel message, one script evaluation on the app's main thread. The cost follows the number of frames, not the bytes: 0.7 – 1.6 ms of CPU per frame over all processes, 1.5 – 8 s for 2,000 printed lines. This topic sends the frames that arrive within a few milliseconds as one message per window.

- In scope (user 2026-12-27 「그냥 너가 판단했을때 부하 부분이 커서 명확하면 알아서 수정해」): the hop from the shell to the page.
- Not in scope: merging in the pump of the agent (it touches the kill order), back pressure from the page, what a hidden view receives (ADR-0056, T-151).
- Canonical ADRs: ADR-0046 (the shell passes frames through without a mirror) · ADR-0231 (no frame is skipped, replay markers in order) · ADR-0006 (lock discipline) · ADR-0056 · ADR-0129.
- Tracking: none.

## Documents

- `trd.md` — Implemented. QA passed 2026-12-28 (release build, plain terminals and one chat). At one line every 31 ms the page gets the same messages as before (1.785 per line, old and new build), so the wait changes nothing there; the CPU at that rate was not measured again.
- `docs/research/terminal-output-batching-2026-12-27.md` — how other apps do it; the ground for landing this.

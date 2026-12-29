# ADR-0564: A terminal replay is drawn at the size of its console, and both sides change size in one step

- Status: Accepted (2026-12-28, basis: S91 TRD review, full, one family, PASS; measured outside the app with a real console; the decisions are Claude's, the user left bugs with one obvious fix to it 2026-12-28) · partly replaced by ADR-0567 (decision 2, one size for the whole replay)
- Related: ADR-0036 (the PTY can belong to another machine) · ADR-0046 (the replay marker) · ADR-0056 (hidden slots measure nothing) · ADR-0195 (a size sent without a connection is lost) · ADR-0226 (an additive field of `SubscribeAck` without a protocol bump) · ADR-0266 (OS facts live in the platform crate) · ADR-0555 (a phone shows the listed size and never sends one) · ADR-0562 (only a resting size is sent) · `docs/process/S91-screen-bugs/trd-resize.md` (design and numbers) · tracking T-348 · Amended by ADR-0567 (decision 2, one size for the whole replay)

## Context
xterm and the Windows console (ConPTY) disagree about what the screen holds after a size change: xterm pulls lines back out of the scrollback, the console does not, and then redraws its whole screen from the top row over them. Of 120 printed lines a slot of 50 rows lost about 95 when it attached to a console of 36 rows, and 10 when the rows grew.

## Decision
1. `SubscribeAck` and the replay marker carry the PTY's size and whether it is a Windows console. The page hears them once the reset is queued and before the first replayed byte. The reset goes through the terminal's own input, behind what still waits to be parsed.
2. The terminal takes the PTY's size, draws the replay, and only then takes the slot's size.
3. xterm's size and the PTY's size change in one step, inside the callback of an empty `terminal.write`, after 50 ms of rest and once the renderer has settled (the DOM and the WebGL renderer measure different cell widths). Only the newest step runs. When one side cannot change, neither does; the only exception is an agent that is gone, whose terminal is fitted alone.
4. No size is sent while a replay is awaited. A reconnect has no send of its own: the step after its replay does it.
5. For a Windows console `windowsPty` is set with the fixed build number 21376.

## Rejected alternatives
- **`windowsPty` alone, sizes as before** — rows down and up within the 50 ms change xterm twice and the console never: lines are doubled. Grounds: measured.
- **Fit the slot first, then draw** (as before) — about 95 of 120 lines lost. Grounds: measured.
- **The facts from the agent list** — a PC's row keeps an old size after a resize, only phones get the list again. Grounds: code.
- **The page's own OS instead of a fact from the PTY's side** — the size has to travel anyway. Grounds: code.
- **The real build number** — below 21376 xterm turns reflow off and guesses wrapped lines: 30 to 73 lines were joined wrongly with 19045 before any resize. Grounds: measured.
- **Rows at once, columns later (VS Code)** — a size per frame, against the ground of ADR-0562. Superset waits 75 ms for both. Grounds: code.
- **Moving the pulled lines out again after the columns grew** — it lost nothing in the measurement, but writes into the terminal behind the program's back and was not tried with full-screen programs. Left open, tracked. Grounds: measured.
- **`terminal.reset()` at the replay's start** (as before) — old output still waiting is drawn into the cleared screen; inside a write callback it leaves the parser in the middle of a sequence. Grounds: code, shown with the real xterm.

## Rationale
The numbers stand in the TRD §1. VS Code replays at the recorded size and changes both sides in one callback; Superset runs its resize only when the parser is idle.

## Consequences / invariants
- Every place that fits a terminal or sends its size goes through the one step in `TerminalSlot.tsx`; a `fit()` beside it brings the lost lines back. The one exception is the `fit()` at mount, on the empty terminal: it sizes the terminal when an older daemon sends no facts.
- The step and every write catch their own errors: a throw inside a write callback stops xterm's parser for good.
- Not covered: columns that grow over wrapped lines (about 12 of 120 lines, as before), sizes that changed inside the history, and old-size bytes still on their way.

# ADR-0565: A loaded history ends with one turn end, and no wait row shows while it loads

- Status: Accepted (2026-12-28, basis: S89 code reviews, full, one family, PASS; QA in the real app; the decisions are Claude's, the user left bugs with one obvious fix to it 2026-12-28) · partly replaced by ADR-0575 (consequence, output an agent makes on its own leaves the row on)
- Related: Amends ADR-0226 (decision 8 the waiting tail) · Amends ADR-0476 (decision 10 the replay end) · ADR-0244 (Esc follows the same signal) · ADR-0475 (the `session/load` replay, unobserved) · ADR-0563 (output cut off for a slow device) · tracking T-341, T-355 · Amended by ADR-0575 (consequence, output an agent makes on its own leaves the row on)

## Context
A chat agent that was ended and resumed showed "Wait … Ns" counting on though nothing was sent. The replay of a `session/load` had no turn boundary, so the slot took the last old turn for a running one. With a boundary at its end the row still stood for 1 to 3 s, from the first history row to that end.

## Decision
1. The end of a loaded history sends one `TurnEnd` with `Completed`, on the unobserved route, only when the replay handed out anything. It means "nothing is running now", not that a turn ran.
2. There is no boundary between the old turns.
3. The slot shows no wait row while the history of a resumed agent loads: from the last reset until a turn boundary or a user bubble with a uuid arrives. `awaiting` switches the row on as before.
4. Once a seq was lost the slot cannot tell, and shows the row: a real turn is never hidden.

## Rejected alternatives
- **`Unknown` or `Interrupted` as the outcome** — draws a marker after every resume. Grounds: code.
- **A boundary after every old turn** — dividers inside every loaded history. Grounds: code.
- **Guess in the slot alone, without the end** — a history that has ended looks like one that still loads, until the next live bubble. Grounds: code.
- **`truncated` of the subscribe answer as the sign of a lost head** — the shell always subscribes from the start, and the daemon never sets it then. Grounds: code.

## Rationale
QA in the real app: before decision 3 the row stood 1.0 to 1.1 s after a resume with a short history and 2.8 s with 16,000 characters.

## Consequences / invariants
- ADR-0226 decision 9 holds: an empty history sends nothing, and the loading stays until input.
- Whoever counts turns must not count this end; it writes no turn observation.
- Output an agent makes on its own after a resume that loaded nothing shows no wait row until its next live turn. Outside a resume such output still leaves the row on (T-355).
- A history longer than the replay ring, viewed from its middle while it loads, shows the row until its end.

# S89 — bugs from the tracking list

- In scope (user 2026-12-28 「명확한것들은 너가 알아서 수정 진행하면 될듯」): the bugs found by the QA of S87 and S88.
  1. T-341 — chat: the "Wait … Ns" row counts on after an agent is ended and resumed, though nothing was sent
  2. T-342 — the DOM-drawn terminal joins lines after a blank line
  3. T-348 — a terminal shows old lines overwritten after a resize
  4. T-347 — the page's memory grows while a terminal writes without end
  5. T-320 — two weak daemon tests
- The cause is found before a fix (ADR-0038): no longer waits, no retries to make a test pass.
- Not in scope: T-345, T-346 (macOS, Linux) · T-349 (values of the output pause) · T-334 (refactoring, another session).

## Result (2026-12-28)

1. T-341: fixed (ADR-0565). 2. T-342: fixed; what is left of the view = T-356. 5. T-320: fixed, and four more tests with the same gap.
3. T-348: cause found, built in S91. 4. T-347: likely cause found, the measurement that proves it waits for the user.

Found on the way: T-355 to T-358.

## Documents

- No TRD: bug fixes. One is written if a fix turns out to need a design decision.

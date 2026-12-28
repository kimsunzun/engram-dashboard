# ADR-0561: A phone asks about its screen only from three unsettled starts in a row on

- Status: Accepted (2026-12-27, basis: tried on the emulator 2026-12-27; main session's judgment, reviewed (one model family))
- Related: Amends ADR-0557 (decision 3 from two unsettled starts in a row) · `docs/process/S75-mobile-client/trd-port.md` E2

## Context

ADR-0557 decision 3 lets the restore question come from two unsettled starts in a row on; the number was marked unverified. On the emulator (API 35, debug build) a healthy app that the user left at once twice in a row, before its tabs came, asked at the third start; so did two force-stops 3 s after opening.

## Decision

1. **The question comes from three unsettled starts in a row on.** The count, what settles a start and the rest of ADR-0557 stay.
2. **An unwritable folder counts nothing** and a state that did not end well is restored without asking; an unanswered crash copy still asks.

## Rejected alternatives

- **Two** - see above. Grounds: measured.
- **Not counting a start the user left before the tabs came** - a state that hangs before the tabs would never be asked about. Grounds: code.

## Rationale

- One more bad start costs a few seconds; a needless question comes to healthy phones.

## Consequences / invariants

- Accepted: a state that freezes the page or kills the app later than 10 s after its tabs were shown settles every time and comes back without a question. The page reports its tabs once; repeating the report at the end of the 10 s would close it.

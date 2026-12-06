# ADR-0250: The usage clock is measured as elapsed time including sleep, and only the rejection is kept on disk by wall clock

- Status: Accepted (2026-09-27, basis: TRD §7 #6)
- Related: TRD §7 #6 · step-log S21

## Context
We had to decide how to keep the clock that measures the time remaining until the usage reset. A pure wall clock can look as if it was rewound, or conversely as if it skipped ahead, when the system sleeps and wakes.

## Decision
The usage clock is measured as **elapsed time including sleep** (monotonic in nature), and **only the rejection (rate limit) state is kept on disk by wall clock** (24-hour cap).

## Rejected alternatives
- **All wall clock** — a rewind (system time going backward · power saving) makes the wait time grow or shrink wrongly.
- **Not saving** — right after a restart, the address that was rejecting would be hit again, sending the request that was just rejected once more.

## Rationale
TRD §7 #6.

## Consequences / invariants
The only usage-related state persisted to disk is the rejection (rate limit), and its cap is 24 hours. Implementation commits: `7aad8f7`, `56776d6`, `c68b885`.

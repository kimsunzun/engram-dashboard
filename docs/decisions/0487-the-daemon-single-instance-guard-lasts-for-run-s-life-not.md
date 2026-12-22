# ADR-0487: The daemon single-instance guard lasts for run()'s life, not the process's; the in-flight create window is a known gap (amends ADR-0352)

- Status: Accepted (2026-12-10, basis: tracking T-98 「Doc gap」 (found 2026-11-10 by the lifecycle-axis review of the master merge `bb062838`) + TRD `docs/process/S60-tracking-quick-wins/trd.md` §3 T-98 + PRD+TRD review PASS 2026-12-10, full, five rounds)
- Related: Amends ADR-0352 (the single-instance guard lifetime in the Rationale) · TRD `docs/process/S60-tracking-quick-wins/trd.md` §3 T-98 · §6 item 3 · tracking T-98 (stays open for the code fix) · ADR-0135 decision 1 (the guard is the held `daemon.json`) · ADR-0291 R16 (one writer per data folder) · `crates/engram-dashboard-daemon/src/lib.rs` (`run`) · `crates/engram-dashboard-daemon/src/main.rs`

## Context
ADR-0352's Rationale says "the single-instance guard holds `daemon.json` for the daemon's life", and the daemon `lib.rs` comment at the guard acquire says "The guard must live for the process lifetime". In the code the guard is a local of `run()` and drops when `run()` returns. `main` is `#[tokio::main]`, so the runtime is dropped after that and waits for running `spawn_blocking` work, including the profile creates in `connection_core.rs`. A create still in flight when the second `shutdown_all` ran can finish after the guard is released and write the roster then (tracking T-98).

## Decision
The single-instance guard holds `daemon.json` for `run()`'s life, not the process's. A create still in `spawn_blocking` when `run()` returns can write the roster after the guard is released; this window is a known gap, tracked as T-98.

## Rejected alternatives
- **Correct ADR-0352's sentence in place** — ADRs are never overwritten; a change is a new number linked to the old one (`docs/decisions/README.md` rule 3).
- **Close the gap in S60 (drain or refuse in-flight creates before the guard drops, or hold the guard until the runtime is gone)** — not rejected, deferred: S60 takes only T-98's doc gap, and the code fix stays open in tracking T-98. weak (main scope decision).

## Rationale
- Code: `run()` in daemon `lib.rs` ends with the shutdown sequence and returns, dropping its locals; `main.rs` is `#[tokio::main]`; `connection_core.rs` runs the creates through `tokio::task::spawn_blocking`.
- ADR-0352's conclusion for the tray 「데몬 켜기」 during a stop (no two daemons on one data folder) holds while `run()` lives; this ADR narrows the stated lifetime so the remaining window is not hidden.

## Consequences / invariants
- The daemon `lib.rs` comment at the guard acquire gets the same correction and cites this ADR.
- Until T-98 is fixed, a daemon started in that window can load the profile file and have it overwritten by the old process's late write. The child itself still dies with the old process's Job.

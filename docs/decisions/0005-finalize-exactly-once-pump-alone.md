# ADR-0005: finalize exactly once (pump alone)

- Status: Accepted (S3, S10 moved into OutputCore)
- Related: CLAUDE.md core invariants · `output_core.rs::{finalized,finish}`

## Context
The terminal transition and notification can arise from several paths (kill, natural exit, fallback), so there is a risk of duplicates and races.

## Decision
The atomic gate `OutputCore.finalized.swap(AcqRel)` emits the terminal transition/notification **exactly once**. The emitter is **the pump alone** (`core.finish(reason)` on EOF detection).

## Rejected alternatives
- **Each path transitions status directly** — if kill and a natural exit fire at the same time, notifications are duplicated and status races. The frontend receives terminal twice.

## Rationale
Master drop → reader EOF wakes the pump once, whichever exit path is taken. If finish happens only at that single point, duplicates are structurally impossible.

## Consequences / invariants
- The transitional `Exiting` is triggered by the manager through `enter_exiting()`; **the terminal states (`Killed`/`Exited`/`Failed`) come from the pump only**.
- The frontend must not decide terminal from status_changed → it decides from `agent-list-updated` (→ together with the ADR-0007 epoch).

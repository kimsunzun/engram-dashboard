# ADR-0477: What S52.5 U2a coding settled in the turn door and the fake ACP agent

- Status: Accepted (2026-12-09, basis: S52.5 unit U2a code review — deep, Claude lead + Claude risk-axis (turn-door ordering) + Codex, 5 fix rounds; Claude reviewers PASS, the fake's record-redaction class held for the user (`docs/tracking.md` T-172); QA full regression + GUI live run PASS)
- Related: ADR-0475 (decisions 11 and 15) · ADR-0476 (decision 3) · ADR-0113 (turn doors; amended in U7)

## Context
U2a laid the ground the ACP link (U2b) is tested on: the turn-signal door of ADR-0475 decision 11, the `SessionId` type, exact-secret redaction, and a script-driven fake ACP agent. Coding and review settled details the TRD left open; U2b, U3 and U4 lean on them.

## Decision
1. **The door takes `DoorSignal`, not `TurnSignal`.** `OutputCore::observe_turn_signal(DoorSignal)` accepts only `Progress` and `Ended(kind)`; an error end rides on an observed event. The caller guarantees every observed emit before the door has applied, and the ACP hold emits a cancelled turn's `TurnEnd` unobserved before its end fold, so the door never takes the seq of an observed `Failed`.
2. **One finalize recheck for both paths.** `record_turn_signal` (behind `emit`) and the door share `apply_turn_signal`; a call racing `finish` may write, have the write taken back and ring once — a spurious wake-up the doorbell receivers re-check (ADR-0113).
3. **Two fake bins, one source.** The agent builds `engram-fake-acp` under `test-support`; the daemon builds the same source as `engram-daemon-fake-acp` under `test-harness` (one name would write the same file in `target/`). The self-dev-dependencies satisfy `required-features`, so no command adds the feature. Unit tests cannot see `CARGO_BIN_EXE_*`; in-crate tests find the bin with `tests/support/fake_acp.rs` `locate_bin`.
4. **The fake compiles `acp/{debug,rpc,schema}.rs` by `#[path]`.** Those files name nothing outside `acp/`, and the fake uses only std, serde, serde_json and the platform crate.
5. **The spawner reports a child's identity.** The process that spawns a child reads its start time while it still holds the child (the pid cannot be reused yet) and reports `fake-acp: pid <tag> <pid> <start>`; tests end children only with `terminate_if_same(pid, reported start)` and never look a start time up themselves.
6. **The fake's record never holds an issued value.** Values under `headers` / `env` (and the token of a `<scheme> <token>` value) are learned and replaced with `<redacted>` in string values and object keys of every later recorded line; there is no opt-out.
7. **Exact secrets first, then the pattern masker** (`acp/redact.rs` `Secrets::mask`), one implementation shared by the mapper and logs (ADR-0476 decision 3; the TRD's §13 order is corrected).

## Rejected alternatives
- Letting the door accept `TurnSignal::Failed` — an equal-seq door end after an observed `Failed` would not fold the error (review). [review]
- One bin name in both packages — both would write `target/debug/engram-fake-acp.exe`. [code]
- Tests looking up a child's start time from its pid — the child may exit and its pid be reused before the lookup (review). [review]
- A `record_secrets` opt-in for tests — it wrote a real handshake bearer to disk (review). [review]

## Rationale
Each decision closed a review finding with a triggering path or a measured fact (the Windows handle-inheritance hold on the client's stdout was measured: EOF waits for the fake's children). QA: full regression and a GUI run where mail parked mid-turn was delivered 34 ms after the turn ended (the refactored emit path); mutations on the door's seq read and the session-id bound were caught.

## Consequences / invariants
- U2b: call the door from `acp-hold` (handshake hold release, end fold) and update the `StatusSink::turn_ended` doc; keep draining the fake's stdout; expect stdout EOF to wait for the fake's children on Windows and stderr EOF to wait for plan children everywhere.
- New fake capabilities extend the script format in `src/bin/fake_acp/main.rs` without breaking existing scripts.
- The held record-redaction details are in `docs/tracking.md` T-172.

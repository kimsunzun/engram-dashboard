# S54 TRD 3 — asset-library tests: budgets only on the op they hold

- Status: Implemented · draft 0.3 · 2026-12-05 · no new ADR (test-only; production time limits of ADR-0360 unchanged).

## Scope
Observed failure (S53 U7 QA, `.claude/handoff/attachments/s53-coding-2026-12-04/s53-u7-qa.md`): `launch::tests::a_mount_only_another_backends_entry_reaches_is_not_stat_ed_by_a_launch` (`crates/engram-dashboard-asset-library/src/launch.rs`) returned `LaunchBlocked { folder:<tmp>\rules, folder-unreadable, "timeout" }` under a full crate run; the base copy failed `folder::tests::bounded_jobs_answer_in_order_within_the_required_budget` and `folder::tests::an_abandoned_call_is_removed_when_it_completes_and_the_next_ask_starts_fresh` (`folder.rs`) under the same load.

Also in scope: `lib.rs` `a_first_scan_whose_wait_for_the_load_judgement_runs_out_records_nothing_and_goes_round` (one flake recorded in a 2026-11-23 handoff; same cause, D4). Out of scope (recorded in tracking, read-only survey): ~30 other tests in this crate that let unheld ops answer within a sub-second wall-clock budget, assert an elapsed upper bound, or a charge lower bound after a sleep; not seen failing — fix when observed, with the same pattern.

## Background (diagnosis, claims)
- Production limits are real behavior (ADR-0360): launch required 60 s / advisory 2 s; reads outside launch `IO_LIMIT` 5 s / advisory 1 s. Tests shrink them to 100–500 ms to cut a deliberately held op quickly.
- The same short budget also covers the ops the test does not hold; they run on real threads (`ThreadSpawn`) and, in the launch test, on real temp-folder IO. Under load they exceed the budget and answer `TIMEOUT` / not checked. Forced delays reproduce all three failure shapes; the proposed fixes pass under the same forced delays.

## Decisions
- **D1 — test bug; production unchanged.**
- **D2 — launch test:** use the settled-IO setup (`Setup { settled_io: true, .. }`, `SettledSpawn` runs a worker inline before the wait starts, so no timeout can happen) and model the dead share by denying `team` (`denied` set) instead of holding its stat; drop the short budget. The property ("a launch never stats `team`") stays asserted by `ops.count("stat", team) == 0`, which is timing-free and stronger than "budget not spent"; the test checks that count before it unwraps the launch result, so a regression reports the stat itself (with `team` denied, a stat would otherwise surface first as a blocked launch). No hold may stay set under settled IO (it would hang inline). The doc comment is rewritten for a denied share.
- **D3 — the two folder.rs tests:** one test-local `ScriptedSpawn` (private to the test module) that counts spawns and runs the spawns whose index is in a given set on a thread and every other spawn inline; inline jobs run under `catch_unwind` so a panic still reaches `WORKER_PANICKED` through `JobGuard`. Bounded-jobs test: threaded = {1} (the held job); abandoned-call test: threaded = {0} (the first, held ask; the second ask makes exactly one spawn, after `assert_inflight_empty`). The held job's `TIMEOUT` stays deterministic because it never answers before its release. Both tests run under the `within` watchdog (the bounded-jobs test already does; the abandoned-call test is wrapped too, covering its first `stat_all`), so a changed dispatch order that would run the held job inline fails instead of hanging. Every existing assertion stays: answer order, timeout charging, panic and spawn-failure reporting, zero-budget behavior (bounded-jobs); removal of the abandoned call and a fresh stat (abandoned-call).
- **D4 — `lib.rs` `a_first_scan_whose_wait_for_the_load_judgement_runs_out_records_nothing_and_goes_round`:** it uses `StatOps` on `ThreadSpawn` with a 300 ms limit, and after the lock is released `judge_at_load` stats both mounts on real threads under that limit — the same cause. Switch to `SettledSpawn`; keep the 300 ms, which is only needed for the reader's wait on the load judgement (`load_judged` condvar) to run out while the library write lock stalls the judge (no IO).
- No budget raised (ADR-0038).

## Test plan
- Each changed test passes; each still fails for the regression it guards (launch: tag rule mutated to stat `team` → the `count` assertion fails at once; folder tests: the full assertion set listed in D3; lib test: its existing assertions).
- Each passes with a forced delay on an unheld op (the diagnosis' forced-delay hooks, applied temporarily).
- Asset-library crate full run.

## Units
- U3 (one coder): D2–D4.

## Review record
- 2026-12-05 · full (Claude + GPT codex) · PASS · draft 0.3.

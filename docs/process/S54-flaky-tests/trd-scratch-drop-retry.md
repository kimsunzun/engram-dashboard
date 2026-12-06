# S54 TRD 2 — scratch drop retry test without a thread race

- Status: Implemented · draft 0.2 · 2026-12-05 · tracking T-157 · no new ADR (test-only; production behavior unchanged).

## Scope
`usage::scratch::tests::drop_retries_a_delete_that_fails_only_briefly` (agent, `crates/engram-dashboard-agent/src/usage/scratch.rs`) failed on master CI with "still there after the lock was released".

## Background (diagnosis, claims)
- The test holds `held.txt` with share mode 0 and a second thread drops that handle after 40 ms; the `ScratchDir` drop must delete the folder within `DELETE_RETRY`.
- CI log timestamps (run 46736191426 attempt 1) show every scratch test stuck in a file close for ~660 ms and released together; the release thread's `CloseHandle` blocked, so the drop used its whole retry budget against a still-held handle and gave up as designed. Forcing that order fails 30/30 with the CI message. Not reproduced naturally (299 runs).
- Production contract (`scratch.rs` module doc, `DELETE_RETRY`): delete failures are ignored after a short retry; `sweep_stale_scratch` removes leftovers at the next start. `is_busy` retries errors 32, 33 and access denied; error 145 is deliberately not retried (ADR-0291 R14).

## Decisions
- **D1 — test bug; production behavior unchanged.**
- **D2 — make the release happen inside the retry, on the same thread.** Move the delete of `Drop for ScratchDir` into `fn remove_scratch(path, pause) -> io::Result<()>`, which uses `DELETE_RETRY` and `retry_busy_with` (today `Drop` calls `retry_busy`, the sleeping wrapper of it) and keeps "missing folder = success". `Drop` calls it with `thread::sleep` and keeps its debug log of the final error, then ignores it — same behavior. The test (renamed `remove_scratch_retries_a_delete_that_fails_only_briefly`) calls `remove_scratch` with a `pause` that drops the held handle on its first call and really sleeps on later calls: the next attempt runs only after `CloseHandle` returned. Assert `Ok`, folder gone, at least one pause (a scanner reopening the file briefly may cost another retry, which the contract allows).
- **D3 — defensive change in a sibling test:** `drop_ignores_a_delete_failure` cleans up with `fs::remove_dir_all(..).expect("cleanup")` right after `drop(locked)` on the same thread; a scanner that reopens the file right after our close (the kind of interference the CI log shows) can make that cleanup fail although nothing in production is wrong → leave cleanup to `TempRoot` (ignores errors). `create_makes_a_fresh_dir_with_the_sweepable_name_and_drop_removes_it` asserts the folder is gone right after writing a file → keep (it tests the production drop end to end); if it ever fails the same way, the contract (sweep at next start) already covers users.
- No timing value changes (ADR-0038).

## Test plan
- The new test passes; a mutation of `DELETE_RETRY.retries` to 0 makes it fail (error 32, folder stays).
- Full agent crate run; the qa binding's full regression.

## Units
- U2 (one coder): D2–D3 in `scratch.rs`.

## Review record
- 2026-12-05 · full (Claude + GPT codex) · PASS · draft 0.2.

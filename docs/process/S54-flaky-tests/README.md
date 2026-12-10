# S54 — flaky tests

Known intermittent test failures that kept turning CI red, fixed at their root cause (ADR-0038: no timing or retry tuning). Tracking: T-167 (holds), T-157, T-59.

## TRDs

- `trd-tree-kill-wait.md` — `drop_kills_the_whole_tree` recurrence after S45 — Implemented (ADR-0454).
- `trd-scratch-drop-retry.md` — `drop_retries_a_delete_that_fails_only_briefly` (T-157) — Implemented.
- `trd-asset-library-test-budgets.md` — asset-library launch-test budgets — Implemented.
- `trd-job-member-list.md` — `a_dead_parent_held_open_is_off_the_list_and_reads_dead` (T-59) — Implemented (production rule held for a user decision, T-167).

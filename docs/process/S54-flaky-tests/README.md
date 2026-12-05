# S54 — flaky tests

Known intermittent test failures that keep turning CI red, fixed at their root cause (ADR-0038: no timing or retry tuning). Tracking: `docs/tracking.md` T-167 (holds), T-157, T-59, and the agent `drop_kills_the_whole_tree` recurrence (T-145 was archived as fixed by S45; it failed again on 2026-12-05) plus the asset-library launch-test flake noted under T-160 on the S53 branch.

## Items

- `usage::process::tests::drop_kills_the_whole_tree` (agent) — recurrence after S45. `trd-tree-kill-wait.md` — Implemented (ADR-0454).
- `usage::scratch::tests::drop_retries_a_delete_that_fails_only_briefly` (agent) — T-157. `trd-scratch-drop-retry.md` — Implemented.
- `launch::tests::a_mount_only_another_backends_entry_reaches_is_not_stat_ed_by_a_launch` (asset-library) and three sibling tests. `trd-asset-library-test-budgets.md` — Implemented.
- `group::tests::a_dead_parent_held_open_is_off_the_list_and_reads_dead` (platform) — T-59. `trd-job-member-list.md` — Implemented (production rule held for a user decision, T-167).

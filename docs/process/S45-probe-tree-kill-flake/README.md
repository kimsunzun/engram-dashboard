# S45 — probe tree-kill flake (T-145)

`usage::process::tests::drop_kills_the_whole_tree` failed intermittently on the CI Windows runner. Fixed in the test only; the cause (a reused parent PID) is in the doc comment of platform `process::child_pids`. Production drop is unaffected. Tracking: T-145.

## TRDs

- none — small fix (test and a doc comment)

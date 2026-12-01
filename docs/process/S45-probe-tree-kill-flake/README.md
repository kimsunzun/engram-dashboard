# S45 — probe tree-kill flake (T-145)

`usage::process::tests::drop_kills_the_whole_tree` fails intermittently on the CI Windows runner: a descendant PID is still alive right after `OsProbeChild` is dropped (CI runs 45761533750 on master, 46398885816 on a branch with master-identical code). Tracking: `docs/tracking.md` T-145.

## TRDs

- (none yet)

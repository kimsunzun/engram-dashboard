# S45 — probe tree-kill flake (T-145)

`usage::process::tests::drop_kills_the_whole_tree` fails intermittently on the CI Windows runner: a descendant PID is still alive right after `OsProbeChild` is dropped (CI runs 45761533750 on master, 46398885816 on a branch with master-identical code). Tracking: `docs/tracking.md` T-145.

Cause (reproduced locally, single-threaded): not ordering or load. `child_pids` matches on the recorded parent PID, and Windows keeps a dead parent's PID there, so when the test's `cmd.exe` gets a reused PID, older unrelated processes (boot-time `csrss.exe` / `winlogon.exe`, outside the Job, access denied → counted alive) look like its children. Fix = test only: descendants from platform `process::subtree` (born after their parent), survivors checked with `pid_alive_with_start_time`; the `child_pids` doc comment no longer claims a live parent makes it safe. Production drop decides by Job membership and is unaffected.

## TRDs

- none — small fix (test and a doc comment)

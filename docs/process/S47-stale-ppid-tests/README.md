# S47 — stale-ppid process-tree tests

Process-tree tests that found descendants by recorded parent PID counted older unrelated processes as children when a tree process reused a dead parent's PID. S45 fixed `usage::process::tests::drop_kills_the_whole_tree` (T-145, archived); this topic applies the same identity-based walk (platform `process::subtree` + start-time liveness) to the codex/claude `backend_contract` Q10 survivor check (tracking T-115) and carries the batched review of the S45 small fix.

## TRDs

- none — small test fixes

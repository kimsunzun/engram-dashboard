# S42 TRD — Unix port, part 1

- Status: edition 1 · 2026-11-29 · ADR-0397 (probe), ADR-0230 / ADR-0266 (platform neutrality)

## Scope and PRD relation

Implements PRD R1–R6. All production changes stay inside `crates/engram-dashboard-platform` (ADR-0266) except one call-site change in agent `transport/spawn.rs`. The `libc` crate is already a unix dependency of `platform`; no new crate.

## Decisions

- D1 Lock: on unix, `open_deny_write` opens read+write+create without truncating, then takes `flock(LOCK_EX | LOCK_NB)` on the descriptor. Contention returns the raw `EWOULDBLOCK` error. The lock lives as long as the returned `File`. `is_sharing_violation` on unix answers true for raw `EWOULDBLOCK`/`EAGAIN`, so `daemon/src/instance.rs` takes the same "maybe already running" branch it takes on Windows. `instance.rs`'s module comment that forbids faking a guard stays true (a held flock is a real guard); update its wording only if it says unix is unsupported.
- D2 Detached launch: on unix, `spawn_outside_job` spawns `exe` directly with stdin/stdout/stderr null and `setsid()` in `pre_exec`, so the daemon leaves the shell's session and process group. The `console` flag has no unix meaning and is ignored. The child is not waited on (the daemon outlives the shell).
- D3 Start time: one opaque `u64` per process, compared only on the same OS. Linux = field 22 of `/proc/<pid>/stat` (starttime in clock ticks since boot; parse after the last `)`). macOS = `proc_pidinfo(PROC_PIDTBSDINFO)` start seconds and microseconds folded into one `u64`. `process_creation_time`, `current_process_start_time`, `process_start` and `presence` all use this source.
- D4 Liveness: `pid_alive` = `kill(pid, 0)` succeeds or fails with `EPERM`; `ESRCH` = dead. `pid_alive_with_start_time` and `presence` additionally require the start time to match. A zombie counts as gone where the OS reports it (Linux state `Z` in `/proc/<pid>/stat`).
- D5 Group: on unix a `GroupOwner` stands for one process group (pgid). The first `adopt(pid)` records `getpgid(pid)` as the group; if that pid is not its own group leader, `adopt` puts it in its own group (`setpgid(pid, pid)`) first. Later `adopt` calls move the pid into the recorded group with `setpgid`. `terminate` = `killpg(pgid, SIGKILL)`; `ESRCH` (group already empty) is success. PTY children already lead their own session and group (portable-pty calls `setsid`), so their adopt just records the pgid.
- D6 Stdio agents: `spawn_piped` asks for `process_group(0)` on unix through a `platform` helper (no `cfg` at the call site, ADR-0266), so the child leads its own group before `adopt`.
- D7 `kill_tree(pid)`: if `getpgid(pid) == pid` then `killpg(pid, SIGKILL)`, else `kill(pid, SIGKILL)`. `terminate_if_same(pid, start)`: check the start time (D3) first; only on a match send `SIGKILL`; answer whether it was sent.
- D8 Not built here (stay as today): `active_processes`, `downgrade`, `member_pids`, `pin_member`, `is_gone`, `watch_births`, `unwatch_births`, `process_parent_table`, `child_pids`, `subtree`.

## Test plan

- New unix tests sit next to the code they test as `#[cfg(unix)]` test functions (not whole-file gates, ADR-0230 decision 2): lock contention (two opens in one process via two descriptors — flock is per open file description); liveness of self / a spawned-then-reaped child / a fake start time; `GroupOwner` terminate kills a grandchild (`sh -c 'sleep 30 & wait'`); `spawn_outside_job` child survives and leads a new session.
- Run on Linux and macOS through the probe only (`gh workflow run cross-platform.yml --ref v0.5.0/feat/unix-port`). Windows: qa binding rows for `platform`, `agent` and `daemon` locally, then `ci.yml` on push.
- Pre-existing unix test failures (cmd.exe / powershell.exe fixtures) are listed in the closing report, not fixed.

## Implementation units (sequential; each ends buildable on Windows)

- U1 Lock (D1): `fs.rs`, check `daemon/src/instance.rs` wording.
- U2 Process identity and kill (D3, D4, D7): `process.rs`.
- U3 Groups and launch (D2, D5, D6): `group/mod.rs`, `spawn.rs`, agent `transport/spawn.rs`.

## Reference

`docs/reference/structure/platform.md` if it exists — update the lines that say these functions are Windows-only. Otherwise none.

## Risks

- Every unix fix round is a CI run (~15 min).
- `setpgid` on a child that has already called `exec` fails with `EACCES`; D5 tolerates it only for the first adopt of a self-led group.

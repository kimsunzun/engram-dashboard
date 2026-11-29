# S42 TRD — Unix port, part 1

- Status: edition 2 · 2026-11-29 (round-1 review fixes) · ADR-0397 (probe), ADR-0230 / ADR-0266 (platform neutrality)

## Scope and PRD relation

Implements PRD R1–R6. All production changes stay inside `crates/engram-dashboard-platform` (ADR-0266) except one call-site change in agent `transport/spawn.rs`. The `libc` crate is already a unix dependency of `platform`; no new crate.

## Decisions

- D1 Lock: on unix, `open_deny_write` opens read+write+create without truncating, then takes `flock(LOCK_EX | LOCK_NB)` on the descriptor (convention: wezterm pidfile, tmux `<socket>.lock`). After locking it compares `fstat` of the descriptor with `stat` of the path; if the inode differs (the file was replaced between open and lock) it closes and retries. The lock file is never unlinked by us. The descriptor is opened `O_CLOEXEC` (std default) so agents never inherit the lock, and the file is created with mode `0600` because it holds the control token (Windows protects it by ACL). Contention returns the raw `EWOULDBLOCK` error; `is_sharing_violation` on unix answers true for raw `EWOULDBLOCK`/`EAGAIN`, so `daemon/src/instance.rs` takes the same branch it takes on Windows (including the existing slow-start `FileBusy` outcome, which behaves the same on both OSes). Accepted gap: unlike Windows, unix cannot stop a third party deleting the lock file while the daemon runs; a daemon started after such a deletion is not excluded. `instance.rs`'s "do not fake a guard" comment stays true; update its wording where it says unix is unsupported, and its test that asserts `Unsupported` off Windows. The Windows test that the held file cannot be unlinked has no unix counterpart (the gap above).
- D2 Detached launch: on unix, `spawn_outside_job` spawns `exe` directly with stdin/stdout/stderr null and `setsid()` in `pre_exec`, so the daemon leaves the shell's session and process group. The `console` flag has no unix meaning and is ignored. A detached waiter thread owns the `Child` and calls `wait()` so an exited daemon does not stay a zombie under the long-lived shell (wezterm and tmux double-fork instead; a waiter thread is less code here and the shell outlives the call). `pre_exec` also resets SIGCHLD to `SIG_DFL` (as portable-pty does), and a failed `setsid` fails the spawn.
- D3 Start time: one opaque `u64` per process, compared only on the same OS. Linux = field 22 of `/proc/<pid>/stat` (starttime in clock ticks since boot; parse after the last `)`). Linux also folds in `/proc/sys/kernel/random/boot_id` so a record from a previous boot never matches (not `btime`, which moves with clock adjustments). macOS = `proc_pidinfo(PROC_PIDTBSDINFO)` start seconds and microseconds folded into one `u64`. `process_creation_time`, `current_process_start_time`, `process_start` and `presence` all use this source.
- D4 Liveness: `pid_alive` = `kill(pid, 0)` succeeds or fails with `EPERM`; `ESRCH` = dead. `pid_alive_with_start_time` and `presence` additionally require the start time to match, keeping the existing meaning that an expected start time of `0` is "unknown" and skips the comparison. A zombie counts as gone on both OSes (Linux state `Z` in `/proc/<pid>/stat`; macOS `pbi_status == SZOMB`), and this rule applies before any start-time match in `pid_alive*`, `presence` and `terminate_if_same` (a zombie answers `Ok(false)` there, like an exited process on Windows).
- D0 Signal guard (applies to every function that signals): pid `0` and pids above `i32::MAX` are rejected with an error before any system call (`kill(0, …)` would hit our own group; a negative cast would hit a group).
- D5 Group (fail-closed): a child cannot change group after it has exec'd, and `spawn()` returns only after exec, so `adopt` never calls `setpgid`. On unix a `GroupOwner` records at most one pgid. First `adopt(pid)`: Ok only if `getpgid(pid) == pid` (the child leads its own group: PTY children via portable-pty's `setsid`, stdio children via D6); it records that pgid and the leader's start time (D3). On macOS, `getpgid` answers `ESRCH` for an unreaped zombie; for a pid the caller holds unreaped, record pgid = pid. Otherwise Err and nothing is recorded. Later `adopt(pid)`: Ok only if `getpgid(pid)` equals the recorded pgid, else Err. `terminate`: nothing recorded → Ok without any system call; never signal a pgid <= 1 or equal to `getpgrp()`; skip the signal when a process with pid == pgid exists with a start time different from the recorded leader's (the number was reused after the group emptied); otherwise `killpg(pgid, SIGKILL)`, `ESRCH` = success. Callers keep their current reap-then-terminate order (no transport changes). Drop: like a Windows Job closing, dropping a `GroupOwner` whose `terminate` never ran calls the same guarded `killpg`, so leftovers die on natural agent exit and on spawn failure after adopt. Accepted gap (convention: process-wrap): descendants that leave the group themselves (`setsid`, `setpgid`, job-control background jobs of an interactive shell in a PTY agent) survive; cgroups are not used.
- D6 Stdio agents: `spawn_piped` asks for `process_group(0)` on unix through a new `platform` helper that does nothing on Windows (not `prepare_tree_root`, which would add CREATE_SUSPENDED and overwrite CREATE_NO_WINDOW). No `cfg` at the call site (ADR-0266).
- D7 `kill_tree(pid)`: if `getpgid(pid) == pid` then `killpg(pid, SIGKILL)`, else `kill(pid, SIGKILL)` (a non-leader's descendants are not reached; callers spawn their roots as group leaders, D6). `terminate_if_same(pid, start)`: Linux opens `pidfd_open(pid)` first, then checks the start time (D3), then signals through `pidfd_send_signal`, so pid reuse after the check cannot redirect the kill (convention: Go `os.Process`). macOS has no pidfd: re-check the start time immediately before `kill`; the remaining window is accepted. Answer whether the signal was sent.
- D8 Not built here (stay as today): `active_processes`, `downgrade`, `member_pids`, `pin_member`, `is_gone`, `watch_births`, `unwatch_births`, `process_parent_table`, `child_pids`, `subtree`.

## Test plan

- New unix tests also cover: the lock is not inherited (hold the guard, spawn `sleep`, drop the guard, re-acquire succeeds while `sleep` lives); `adopt` of a non-leader fails and `terminate` with nothing recorded sends nothing. They sit next to the code they test as `#[cfg(unix)]` test functions (not whole-file gates, ADR-0230 decision 2): lock contention (two opens in one process via two descriptors — flock is per open file description); liveness of self / a spawned-then-reaped child / a fake start time; `GroupOwner` terminate kills a grandchild (`sh -c 'sleep 30 & wait'`); `spawn_outside_job` child survives and leads a new session.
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
- Packaged sandboxes (Flatpak, snap, a systemd scope with control-group kill) can still take the daemon down with the shell; out of scope until packaging is chosen.

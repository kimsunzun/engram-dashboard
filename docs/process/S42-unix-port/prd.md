# S42 PRD — Unix port, part 1: fill the process and lock stubs

## 1. What · why

The workspace compiles on Linux and macOS (cross-platform probe, ADR-0397), but the app does not work there: the `platform` crate's non-Windows branches are stubs. The daemon refuses to start (its single-instance lock returns `Unsupported`), the shell cannot launch the daemon (the launch path is WMI-only), process liveness answers are constants, and stopping an agent leaves its grandchildren alive. This part fills the stubs the app needs to run on unix.

## 2. Scope / non-goals

In scope (`crates/engram-dashboard-platform`, plus the one agent caller noted):
- Single-instance lock (`fs::open_deny_write` and how its "held by another" error is recognised).
- Detached launch of the daemon (`spawn::spawn_outside_job`).
- Process liveness and identity (`process_start`, `process_creation_time`, `current_process_start_time`, `pid_alive`, `pid_alive_with_start_time`, `presence`, `terminate_if_same`).
- Process-tree teardown (`group::GroupOwner` new/adopt/terminate/drop), and stdio agents getting their own process group (agent `transport/spawn.rs` `spawn_piped`).

Non-goals (stay stubbed; later parts): window placement, cursor and tab drag between windows, snap overlay, `file_holders`, case-folded `path_key` on macOS, birth watching and leftover reaping (`watch_births`, `member_pids`, `pin_member`), killing agents when the daemon itself crashes (no unix equivalent of Job kill-on-close is built here), GUI checks on real machines, and the test-fixture failures (cmd.exe / powershell.exe fixtures) beyond what this part's own tests need.

## 3. Requirements

- R1 On unix, a second daemon start with the first still running is refused as "already running" (or `FileBusy` while the first has not published its record yet — same as Windows), and a start after the first has died succeeds.
- R2 On unix, the shell can launch the daemon detached from the shell's session, with stdio closed, and the daemon outlives the shell.
- R3 On unix, liveness answers are real: a dead pid is reported dead, a live pid alive, and a reused pid (different start time) is not mistaken for the original.
- R4 On unix, stopping an agent (and an agent exiting on its own) kills every descendant that stays in the agent's process group (PTY agents and stdio agents). Descendants that leave the group themselves (`setsid`, `setpgid`, job-control background jobs) are an accepted gap; a Windows Job catches them.
- R5 `terminate_if_same` works on unix without a pid-reuse window on Linux when `pidfd_open` succeeds for the caller (macOS, and Linux where `pidfd_open` is unavailable or blocked, keep a check-then-kill window). `kill_tree` has no production caller and stays unsupported.
- R6 Windows behaviour is unchanged.
- R7 On unix the daemon's token file (`daemon.json`) is owner-only (`0600`).

## 4. Acceptance criteria

- AC1 The cross-platform probe's `backend` job compiles and runs this part's new unix tests green on `ubuntu-latest` and `macos-latest` (other pre-existing unix test failures are listed, not fixed).
- AC2 `ci.yml` (Windows) stays green.
- AC3 New unix tests cover: lock held → second open fails as sharing violation; dead / live / reused-pid liveness; group terminate kills a grandchild that stays in the group; detached spawn survives its parent; `daemon.json` is `0600`.

## 5. Open decisions

None for the user — every choice here is internal (system calls, error mapping). Main defaults are in the TRD.

## 6. Risks

- Unix behaviour cannot be run locally (no Linux or Mac); every unix check goes through the probe, so each fix round costs a CI run.
- `flock` locks the inode, not the path: if a user deletes the lock file or the data folder while a daemon runs, a second daemon can start (Windows refuses the delete). Accepted residual for this part.
- macOS has no `/proc`; start time comes from `proc_pidinfo`, a different code path from Linux.

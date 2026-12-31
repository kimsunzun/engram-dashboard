# ADR-0434: Unix port part 1 coding decisions - lock file guards, child reaping, group sweep after the agent exits, pids above i32 max

- Status: Accepted (2026-12-02, basis: S42 part 1 code review — lead, risk-axis and cross-family reviewers — and the cross-platform probe; scope stance "convention-level handling is enough" recorded for S42 in tracking T-140) · partly replaced by ADR-0562 (decision 3, the group sweep on Windows) · partly replaced by ADR-0604 (decision 3)
- Related: ADR-0430 (unix implementations, the decisions these extend) · ADR-0257 (Gone only on certain absence) · ADR-0135 (instance lock carries the connection record) · ADR-0266 (OS branches only in the platform crate) · Amended by ADR-0562 (decision 3, the group sweep on Windows) · Amended by ADR-0604 (decision 3)

## Context
ADR-0430 set the unix design for the lock, the detached launch, process identity and process groups. Implementing it, the S42 part 1 code review found gaps the TRD had not covered: the lock opener followed a symlink or a hard link at `daemon.json` and would truncate the other file when the daemon published its record; macOS evaluates extended ACLs before mode bits, so `0600` alone could still expose the control token; a stdio child still running when its transport dropped stayed a zombie until the daemon exited; a PTY agent that exited on its own while a same-group descendant ignored SIGHUP and held the terminal never finished its session, so its group was never ended; a pid above `i32::MAX` in a record read as alive. These decisions close those gaps; later unix work relies on them.

## Decision
1. **Lock file guards (unix).** The record file is opened with `O_NOFOLLOW`; after locking, the opener refuses (an `Io` error, nothing written, mode untouched) when the path is a symlink or the file has more than one hard link. On macOS the extended ACL on the locked descriptor is reset to empty; when the volume answers ACL updates as unsupported (`ENOTSUP` / `EOPNOTSUPP`) the ACL is read back — no ACL is accepted, any entry fails closed. Linux needs no step: after `fchmod 0600` the POSIX ACL mask grants named entries nothing.
2. **Child reaping (unix).** A stdio or codex child that is still running when its owner drops is handed to a waiter thread (platform `spawn::release_child`) after the group owner's kill, so it never stays a zombie; an already exited child is reaped on the spot. Windows only drops the handle, as before.
3. **Group sweep after the agent exits (PTY).** Once the PTY watcher has reaped the agent, it ends what is left of the agent's process group (`GroupOwner::after_leader_exit` → `LeaderExitSweep::end_rest`: the same guarded `killpg` as `terminate` on unix, no system call on Windows). Owner and sweep share one "ended" flag: a sweep sets it only after a successful kill and then disarms the owner's later `terminate` / drop; a sweep that finds the group already ended sends nothing. PTY shutdown skips portable-pty's raw-pid SIGHUP when the child has already been reaped.
4. **Pids above `i32::MAX` name no process on unix.** `presence` and `process_start` answer Gone and `pid_alive_with_start_time` answers false (certain absence, ADR-0257); pid 0 stays Unknown; every signal-sending function refuses both before any system call.
5. **Descriptor loop cap.** Where `close_range` is unavailable, the detached launch marks descriptors close-on-exec up to the descriptor limit, capped at 65,536, and uses the cap when the limit is infinite or unreadable.

## Rejected alternatives
- **Fail closed whenever an ACL call answers unsupported** — stops the daemon from starting on volumes without ACL support (FAT, exFAT; the release data folder sits next to the executable, possibly on a USB drive), where no per-file protection exists anyway. Basis: review.
- **A waiter thread for every dropped child on Windows too** — changes Windows teardown (an extra thread and an open handle until the Job kills the child) while S42 requires Windows behaviour unchanged (PRD R6). Basis: review.
- **Leave natural-exit cleanup to the owner drop after the pump ends** — a same-group descendant that ignores SIGHUP keeps the terminal open, the pump never sees end of file and the owner never drops. Basis: review.
- **Claim the shared "ended" flag before the sweep's kill** — a concurrent owner terminate sees the flag and returns; if the sweep's kill then fails nobody ends the group. Basis: review.

## Rationale
- S42 part 1 code review (three reviewers, four rounds) raised each gap with a trigger path; each fix was confirmed by the reviewer who raised it.
- Cross-platform probe (ADR-0397) runs on ubuntu-latest and macos-latest exercise the new unix tests, including symlink and hard-link refusal, macOS ACL removal, a child that closes stdout before exiting, and a hangup-ignoring descendant after a natural PTY exit.

## Consequences / invariants
- The guards live in `crates/engram-dashboard-platform` (`fs.rs`, `spawn.rs`, `group/mod.rs`, `process.rs`); the agent transports call them without `cfg`.
- Accepted residuals: a macOS mount that enforces an extended ACL yet reports both ACL reads and updates as unsupported can still expose the token file; if the leader's start time cannot be read the owner's kill is skipped and a waiter thread stays parked until the child exits on its own; a failed `terminate` is not retried by the owner's drop; a sweep and an owner ending the group at the same moment may both send the guarded kill.

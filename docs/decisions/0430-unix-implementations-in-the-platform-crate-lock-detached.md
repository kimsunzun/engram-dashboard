# ADR-0430: Unix implementations in the platform crate - lock, detached launch, process identity and process groups

- Status: Accepted (2026-11-29, basis: user decision 2026-11-29 (「다른 OS 구현은 만들지 않는다 — 문구는 빼면 될듯」) + TRD `docs/process/S42-unix-port/trd.md` edition 5 + three-reviewer PRD+TRD review) · partly replaced by ADR-0445 (decision 2 detached launch result)
- Related: Amends ADR-0266 (decision 7) · ADR-0397 (cross-platform probe) · ADR-0230 (platform neutrality) · ADR-0135 (instance lock) · ADR-0343 (decision 3, no pid-reuse window on restart) · ADR-0257 (Gone only on certain absence) · ADR-0292 (decision 6, group owner drop ends the CLI) · Amends ADR-0343 (decision 3 on macOS and on Linux without pidfd) · Amended by ADR-0445 (decision 2 detached launch result)

## Context

ADR-0266 decision 7 said the platform crate's separation creates no implementation for another OS: non-Windows branches stay placeholders. The product is now meant to run on Linux and macOS (ADR-0397). The probe shows the workspace compiles there, but the placeholders stop the app from working: the daemon refuses to start (the instance lock answers `Unsupported`), the shell cannot launch the daemon (WMI only), liveness answers are constants, and stopping an agent leaves its descendants alive.

## Decision

Decision 7 of ADR-0266 no longer holds. The platform crate carries real unix implementations, still only inside the platform crate (ADR-0266's other decisions and ADR-0230 stand). The first set (S42 part 1):

1. Instance lock: `flock(LOCK_EX | LOCK_NB)` on the record file, inode recheck after locking, never unlinked by us, created `0600` because it holds the control token.
2. Detached daemon launch: direct spawn with `setsid`, stdio null, inherited descriptors marked close-on-exec (never closed — closing would also close std's exec-error pipe), a waiter thread created before the spawn reaps the child.
3. Process identity: start time from `/proc/<pid>/stat` (Linux, folded with `boot_id`) and `proc_pidinfo` (macOS), monotonic in creation order; zombies read as gone; `terminate_if_same` signals through a pidfd on Linux. ADR-0343 decision 3 (no pid-reuse window on a forced restart) is amended: on macOS, and on Linux where `pidfd_open` is unavailable or blocked, a check-then-kill window remains.
4. Process groups: a `GroupOwner` records the child's own process group only (fail-closed), `terminate` and drop use a guarded `killpg`.

The platform `lib.rs` header (invariant 3 and the `libc` dependency line) is rewritten to match. Branches not listed (window, input, snap overlay, `file_holders`, birth watching, `kill_tree`) stay placeholders until a later part.

## Rejected alternatives

- **Keep decision 7 and put unix code elsewhere** — moves OS branching out of the platform crate, which ADR-0266's remaining decisions and ADR-0230 forbid.
- **Implement every placeholder at once** — window and input behaviour cannot be checked without a real desktop; the first set is what the app needs to run at all.

## Rationale

- User decision 2026-11-29: macOS and Linux support is wanted; the wording that forbids other-OS implementations is removed.
- Probe runs (ADR-0397) and a scout inventory of the placeholders; conventions checked in wezterm, tmux, process-wrap and Go `os.Process`.

## Consequences / invariants

- Unix code still lives only in `crates/engram-dashboard-platform` (CI platform gates 4–6 unchanged).
- Accepted unix residuals: deleting the lock file or data folder while a daemon runs lets a second daemon start; descendants that leave the process group survive teardown; no kill-on-close when the daemon itself crashes; macOS and Linux without pidfd keep a check-then-kill pid-reuse window in `terminate_if_same` (unbounded under descheduling, needs pid reuse); a process group number reused within milliseconds after the agent group emptied, by a group whose creator also exited, can be hit by `terminate`; a 24-bit boot_id hash collision with the same pid and start tick can match a previous boot's record; an inherited descriptor above the close-on-exec loop bound can reach the daemon where `close_range` is unavailable; creation order of start times holds within one boot and, on macOS as on Windows, only while the wall clock does not move backward.

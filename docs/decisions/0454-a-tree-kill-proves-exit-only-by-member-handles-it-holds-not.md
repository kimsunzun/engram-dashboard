# ADR-0454: A tree kill proves exit only by member handles it holds, not by the job count

- Status: Accepted (2026-12-05, basis: S54 diagnosis with forced and natural repro · OSS survey · TRD review full PASS)
- Related: ADR-0275 (TreeRoot) · ADR-0266 (platform crate rules) · ADR-0038 (no timing fix for flakes)

## Context
`usage::process::tests::drop_kills_the_whole_tree` kept failing intermittently ("descendants alive after drop returned") after S45. On Windows 11 26200 the job's `ActiveProcesses` count reads 0 and its PID list is empty about 0.2 ms after `TerminateJobObject`, while members exit 3–80 ms later. `TreeRoot::members_gone` was `active_processes() == 0`, so a caller's wait ended as soon as the root exited and descendants could still be alive. Forced repro (slow-exiting grandchild): 10/10; natural under load: 1/100. Microsoft documents `TerminateProcess` (and so `TerminateJobObject`) as asynchronous, with a wait on the process handle as the only proof of exit; job completion-port messages are not guaranteed to be delivered.

## Decision
- The job count and PID list are hints. Exit of a tree is proven only by wait handles the `TreeRoot` holds on its members.
- `TreeRoot::kill` (Windows) lists the members once and pins each (query + synchronize, job membership checked) before `terminate`; `terminate` always runs, even after a listing or pin error. Pins live in the `TreeRoot` and accumulate across kills.
- `members_gone` is true only when coverage is complete (no listing or pin error in any kill), every pinned handle reports exited, and the count is 0. With incomplete coverage it stays false ("exit not proven"), so the caller's bounded wait ends with its own warning.
- `kill` and `members_gone` serialize on one mutex. The sequence runs over a small private trait so it is tested with a scripted fake.
- Platform logs nothing here; `TreeRoot` reports `coverage_complete()` and `late_member()` (`NotSeen` · `Possible` · `Unknown`) and callers log.
- Accepted residual: a process born after the listing and before `terminate` is killed by the job but not waited for; `TotalProcesses` growth across the kill reports it as `Possible` without blocking. (User decision pending; this is the default.)

## Rejected alternatives
- Trust the job count or `JOB_OBJECT_MSG_ACTIVE_PROCESS_ZERO` (process-wrap, Bazel) — measured: both reach zero before the members exit (measured).
- Wait on the job handle itself — documented as signaled only for the end-of-job time limit, not after `TerminateJobObject` (review).
- Re-list until no new PID appears before the kill — unbounded for a member that keeps spawning, and it only shrinks the late-birth window (review).
- Pin every member at birth through `watch_births` — completion-port delivery is not guaranteed and one watcher per group is the contract (review).
- Treat `TotalProcesses` growth as "not proven" — growth is often a process that was listed and pinned anyway, and blocking would turn every spawn during a kill into a full `KILL_WAIT` (review).
- Report "gone" with a warning when coverage is incomplete — a known unpinned member could then be alive at return, the original bug class (review).

## Rationale
Diagnosis instrumentation (`.claude/handoff/attachments/s54-killed-diagnosis-2026-12-05/`): count 0 at 149–1135 µs after the kill, members exiting until ~77 ms. OSS: Chromium waits on per-process handles; old cargo `util/job.rs` pins and waits per member; process-wrap and Bazel trust the count and the completion message. TRD `docs/process/S54-flaky-tests/trd-tree-kill-wait.md` passed full review (Claude + GPT codex).

## Consequences / invariants
- `crates/engram-dashboard-platform/src/spawn.rs` `TreeRoot::kill` / `members_gone` carry this ADR as their comment anchor; a change that decides tree exit from the count alone breaks it.
- Callers (`OsProbeChild` in agent `usage/process.rs`, `codex_launch_live.rs` `end_tree`) say "exit could not be confirmed" when their bounded wait runs out.
- A pin error now costs the caller its full wait (2 s for `OsProbeChild`) instead of a false "gone".

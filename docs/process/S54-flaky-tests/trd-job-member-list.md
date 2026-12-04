# S54 TRD 4 — the member-list test tolerates the transient exit gap

- Status: Implemented · draft 0.2 · 2026-12-05 · tracking T-59 · no new ADR (test-only; production completeness rule unchanged — the relaxed rule is held for a user decision, T-167).

## Scope
`group::tests::a_dead_parent_held_open_is_off_the_list_and_reads_dead` (platform, `crates/engram-dashboard-platform/src/group/mod.rs`) failed on CI run 38225403350: "member list not complete within 4 tries — members 2 · listed 1 · asked 512 · not truncated".

## Background (diagnosis and OSS survey, claims)
- `member_pids_with_capacity` (`group/windows.rs`) accepts a reply only when it is whole and `listed == NumberOfAssignedProcesses`; otherwise it re-asks (`MEMBER_LIST_ATTEMPTS` = 4) and returns `Err`.
- When a member's termination begins, the kernel drops it from `ActiveProcesses` and the PID list before `NumberOfAssignedProcesses`, so a whole reply can show `assigned > listed` for a short time. Measured locally on natural exits: the missing PID was already signaled in 41/41 mismatches; but ADR-0454 measured the list empty ~0.2 ms after `TerminateJobObject` while members exit 3–80 ms later, so "off the list" means "termination has begun", not "exited". On a loaded CI runner the gap outlived 4 back-to-back queries (inferred).
- OSS: cargo, hcsshim, VirtualBox, Windows Terminal trust a whole reply; ASP.NET Core Module compares the counts (strict, like ours). Chromium notes a process whose termination began leaves the list while still a job member.

## Decisions
- **D1 — production keeps the strict rule** (whole reply AND counts agree). Its callers fail closed on `Err`: a claude interrupt episode skips its hook-leftover sweep (ADR-0262 decision 3 "the list is used only when complete"), `TreeRoot::kill` marks coverage incomplete (ADR-0454). Relaxing to "a whole reply is complete" would drop that fail-closed edge for members that are terminating but not yet signaled (review); it is held for a user decision (T-167) with this cost/benefit.
- **D2 — the test's claim is narrowed to what the rule promises.** Today the test demands `member_pids()` be `Ok` on every call ("the list must be complete even with a member that ended but is held by a handle"). The real property is that an ended, handle-held member does not keep the list incomplete forever. Inside the existing bounded `wait_until`, a transient `Err` is treated as "not yet" (the closure returns `None`), so the test still fails — by the wait's bound — if the list never becomes complete or P never leaves it; on that failure the message carries the last `Err` text and says which of the two it was. The two test comments that state completeness on every call are rewritten.
- **D3 — doc comments** of `JobObjectHandle::member_pids` / `GroupRef::member_pids` / agent `ProcessGroup::member_pids` add one line: the list can be transiently incomplete (`Err`) while a member's termination is in progress — the count mismatch can last briefly even after the member's handle signals exit; callers fail closed.
- No retry count or timing value changes (ADR-0038).

## Test plan
- The changed test passes 50× alone and under one load loop; it still fails when the list never completes (temporary check: make the test's list call always return `Err` → the wait runs out with the last error in the message).
- Platform crate; QA real-process Job lane.

## Units
- U4 (one coder): D2–D3. Other tests that `expect` a complete list (agent `transport/stdio.rs`, platform `spawn.rs`) have no member exiting at that point — left as they are; widen D2 to them only if they flake.

## Review record
- 2026-12-05 · full (Claude + GPT codex) · PASS · draft 0.2.

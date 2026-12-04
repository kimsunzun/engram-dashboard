# S54 TRD 1 — tree kill waits on the members' own handles

- Status: draft 0.5 · 2026-12-05 · basis: diagnosis in `.claude/handoff/attachments/s54-killed-diagnosis-2026-12-05/s54a-job-count-early-diag.patch` (instrumentation) and the OSS survey summarized under Background · ADR: to be written after review (D1).

## Scope and relation to the topic

First item of S54 (flaky tests). The test `usage::process::tests::drop_kills_the_whole_tree` (agent) fails intermittently with "descendants alive after drop returned". The test is right; production returns early.

Out of scope: the other three S54 flakes (separate TRDs) and every kill path that does not use `TreeRoot::members_gone` (only `spawn.rs` reads `active_processes()`; checked with `rg "active_processes\(\)" crates src-tauri/src`).

## Background (measured, Windows 11 26200)

- After `TerminateJobObject`, the job's `ActiveProcesses` count reads 0 and `JobObjectBasicProcessIdList` is empty about 0.2 ms later, before any member has exited. Members (root `cmd.exe`, `ping`, `conhost`) exit 3–80 ms later.
- `TreeRoot::members_gone()` (`crates/engram-dashboard-platform/src/spawn.rs`) = `active_processes() == 0`, so it is true almost at once. `OsProbeChild::tree_gone` (`crates/engram-dashboard-agent/src/usage/process.rs`) therefore reduces to "the root exited", and its drop can return with live descendants. Forced repro (slow-exiting grandchild): 10/10; natural under load: 1/100.
- Documented semantics: `TerminateProcess` is asynchronous and only a wait on the process handle proves exit; `TerminateJobObject` acts as `TerminateProcess` per member; IOCP job messages are not guaranteed to be delivered; PIDs without an open handle can be reused.
- OSS: process-wrap and Bazel trust the job count / `ACTIVE_PROCESS_ZERO` (the signal measured early here); Chromium waits on per-process handles; old cargo (`util/job.rs`) loops list → open handle → `IsProcessInJob` → terminate → wait per handle until nothing is left.

## Decisions

- **D1 — exit is proven only by handles we hold.** The job count and PID list are hints, never the proof that the tree has ended. (ADR to record; comment anchor on `members_gone` and `kill`.)
- **D2 — pin before the kill, one pass.** `TreeRoot::kill` (Windows) lists the job's members once and pins each with a wait handle (`member_pids` + `pin_member(pid, false)` through `self.group.downgrade()`; `pin_member` opens query + synchronize only, checks job membership, and returns `Ok(None)` for a gone or foreign PID), then calls `terminate`. One pass keeps `kill` bounded (no re-listing loop); a second pass would only shrink the D4 window. Pins are kept in the `TreeRoot` (interior mutability; `kill` stays `&self`) until it drops, and a later `kill` adds to them.
- **D2a — `terminate` always runs.** A listing error (`member_pids` `Err`, e.g. the list not complete within `MEMBER_LIST_ATTEMPTS` on a tree that is spawning) or a pin error (access denied, `IsProcessInJob` failure) does not skip `terminate`. Such a pass leaves members unknown (list error) or a known member unpinned (pin error): the tree's coverage becomes incomplete (sticky for the `TreeRoot`; after `terminate` the listing is empty, so it cannot recover).
- **D3 — `members_gone` is true only when coverage is complete, every pinned handle reports exited, and the job count is 0.** `PinnedMember::exited()` returning `Err` counts as not exited. A failed count query counts as 0 (today's meaning). Before any `kill`, no pins exist and the count alone decides (unchanged). With incomplete coverage `members_gone` stays false ("exit not proven"); so does a pin whose `exited()` keeps failing. The caller's bounded wait then runs out — `OsProbeChild` waits the full `KILL_WAIT` (2 s) and warns; `codex_launch_live` `end_tree` fails after 10 s. Expected to be rare (members are our own children under the same token; a pin error was never observed) — the cost is stated, not hidden.
- **D3b — platform reports, callers log.** `kill` logs nothing (platform prints only where there is nowhere to return to — crate `Cargo.toml` note, ADR-0266 decision 9). `TreeRoot` exposes what it knows: `coverage_complete()` (bool) and `late_member()` (D4: `NotSeen` · `Possible` · `Unknown` when the accounting read failed). POSIX: `true` and `NotSeen`. `OsProbeChild`'s timeout warning and `codex_launch_live`'s failure message say "exit could not be confirmed" for any unsuccessful wait (adding "coverage incomplete" when that is the case) instead of "outlived the kill". `OsProbeChild::kill_tree` reads `late_member()` right after each `TreeRoot::kill` (the deadline kill and the drop kill both) and logs `Possible` / `Unknown` at debug, so a later kill cannot overwrite an earlier report before it is seen.
- **D3a — the decision and the kill sequence are testable without the OS.** The decision is a pure function of (coverage complete, each pin's exited result, count result). The kill sequence (list → pin → terminate, coverage bookkeeping, pins kept across kills) and `members_gone`'s input gathering both run over a small private trait for the job operations they need (list members, pin member, terminate, read accounting = count + total), with an associated pin type that answers `exited()`; the real group implements it with `PinnedMember` (ADR-0266 decision 5: a test fake is the caller's small trait). State lives in one `KillState<Pin>`; `TreeRoot` stays non-generic and holds `Mutex<KillState<PinnedMember>>`. `kill` holds that mutex from the listing through `terminate` and the post-read, and `members_gone` takes the same mutex, so a poll after termination began always sees the pins and coverage of that kill before it can accept a zero count. Production `kill` / `members_gone` and the tests call the same generic functions.
- **D4 — accepted residual (user decision pending; default = accept and report):** a process born after the listing and before `terminate` is killed by the job but not waited for. `watch_births` cannot close it (delivery not guaranteed, one watcher per group). `kill` reads the job's `TotalProcesses` (same accounting query as the count) before the listing and after `terminate`; growth sets `late_member()` to `Possible`; a failed read sets `Unknown`. Unlike D2a this does not make `members_gone` false: growth is only a possibility (a process born between the pre-read and the listing was listed and pinned), and blocking on it would turn every spawn-during-kill into a 2 s wait. A failed accounting read means the diagnostic is unavailable; it never changes the kill result.
- **D5 — POSIX unchanged** (`members_gone` stays true; the branch is not compiled today).
- No change to `KILL_WAIT`, poll intervals or any timing value (ADR-0038).

## Boundaries

- `crates/engram-dashboard-platform/src/spawn.rs` `TreeRoot` (fields, `kill`, `members_gone`, doc comments, the pure decision function). Group API is reused (`PinnedMember::exited()` already answers without blocking); the only addition is reading `TotalProcesses` next to `active_processes` in `group/windows.rs` / `group/mod.rs`. The comments of `GroupOwner::terminate` and of the Windows accounting helper that call the count the completion check are corrected.
- Callers: `OsProbeChild::wait_tree_gone` / `tree_gone` (agent `usage/process.rs`) and `codex_launch_live.rs` `end_tree` keep their waits and change only their timeout message (D3b); `OsProbeChild::kill_tree` adds the debug log of D3b; daemon `src/bin/roundtrip_smoke.rs` `end_tree` calls `kill` only and reaps the root — unchanged. Exit proof covers the members captured at the listing (D4) and holds when the caller's bounded wait succeeds.
- Reference to fix: none (`docs/reference/architecture.md` does not describe this); comments on `TreeRoot::kill` / `members_gone` carry the contract.

## Test plan

- Platform, deterministic — decision function: incomplete coverage → false; any pin not exited or `Err` → false; count > 0 → false; all exited + count 0 → true; no pins + count 0 → true; count `Err` + all exited → true; count `Err` + incomplete → false.
- Platform, deterministic — kill sequence and `members_gone` over the scripted fake, through the same generic functions production uses: `terminate` runs after a list error and after a pin error (and coverage is then incomplete); a second `kill` whose listing is empty keeps the first kill's unexited pin — `members_gone` is false, and true on the next call once the fake signals that pin; a count-query failure; `TotalProcesses` growth gives `late_member() == Possible` and leaves `members_gone` to the pins; no growth gives `NotSeen`; a failed accounting read gives `Unknown` and leaves `kill`'s result unchanged.
- Platform, real process (pass direction deterministic): slow-to-exit member (self-relaunching helper touching a large allocation, as in the diagnosis); after `kill`, the test polls `members_gone()` and, the first time it is true, checks its own held handle of that member — it must already be exited. On today's code this fails with high probability (10/10 measured), not certainty; record it as probabilistic.
- Agent, real process: the same slow grandchild under `OsProbeChild`; after drop returns every descendant has exited. The helper must exit well within `KILL_WAIT` (2 s; measured ~0.1 s) — state the margin in the test.
- Existing `drop_kills_the_whole_tree` and the `spawn.rs` TreeRoot tests stay green; loop the original test 100× under the full `usage::` run.
- QA: qa binding table — platform and agent Rust sources → full regression (+ the real-process Job lane if `group/**` changes).

## Units

- U1 (one coder): D2–D4 in `spawn.rs` (+ the accounting read in `group/`), the caller messages of D3b, the three test groups above, comments.

## Review record

- 2026-12-05 · full (Claude + GPT codex) · PASS · draft 0.5 (uncommitted at review; committed with this line).

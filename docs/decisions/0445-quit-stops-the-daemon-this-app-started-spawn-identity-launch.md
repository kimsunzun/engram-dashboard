# ADR-0445: Quit stops the daemon this app started — spawn identity, launch admission closed by Quit, identity-checked kill of an unpublished daemon and at the Exit bound

- Status: Accepted (2026-12-03, basis: user decisions 2026-12-03 S2-D6 and S2-D7 (TRD §16), main decisions M19, M24, M25, PRD+TRD review passed with holds (cb15d5d1, a8df2d05))
- Related: Amends ADR-0350 (decision 3 Exit never kills and its Consequences line) · Amends ADR-0352 (decision 3 Exit never kills) · Amends ADR-0430 (decision 2 detached launch result) · ADR-0442 (the one start entry) · ADR-0443 (exiting flag) · ADR-0444 (Stopping state) · ADR-0343 and ADR-0356 (no-target outcomes) · ADR-0196 (dead record check) · ADR-0135 (instance lock) · TRD `docs/process/S53-tray-only-launch/trd.md` §6-2 · §16 · §17 · PRD R13 · `crates/engram-dashboard-platform/src/spawn.rs` · `src-tauri/src/daemon_client/shutdown.rs`

## Context
Quit (`quit_app`, on the main thread) stops the daemon with `StopPlan::Exit`: 3 s graceful + 1 s, and `Exit` never kills (ADR-0350 decision 3, kept by ADR-0352 decision 3). With a start at launch (ADR-0442) a Quit can now meet a daemon that is still starting, and the app had no way to recognise one: the platform launch returned no identity — on Windows only `ReturnValue` of WMI `Win32_Process.Create` was read, on unix the child handle went straight to a reaper thread (`spawn_outside_job` — "no pid, no waiting"; ADR-0430 decision 2) (TRD F13). A daemon spawned just before Quit could publish `daemon.json` after the app had gone and run on without it. An earlier TRD edition waited a fixed `START_WAIT_CUTOFF` (+1.5 s) for it.

Facts used: `daemon.json` carries the daemon's pid and process start time (0 when the daemon could not read its own), and `platform::process::terminate_if_same(pid, start_time)` is the identity-checked kill the `User` stop already uses (F13). A fresh daemon starts no agent before or after it publishes (boot restore off — F14). On Windows agents live in a `KILL_ON_JOB_CLOSE` Job owned by the daemon, so they end when the daemon exits, gracefully or killed; on unix what happens to agents after a daemon kill is not verified (F16).

## Decision
1. **Spawn identity is captured inside the platform crate.** The detached launch returns `(pid, start time)` or "none" (OS branches stay in `crates/engram-dashboard-platform`):
   - Windows: `Win32_Process.Create`'s `ProcessId` out-parameter, then a new platform function opens that pid and accepts it only if its image is the daemon exe — compared by file identity (`fs::identity`, volume + file id) or case-insensitively after canonicalizing — and its creation time is not later than the instant `Create` returned, read with `GetSystemTimePreciseAsFileTime`.
   - Unix: the child's pid and start time, read before the child handle goes to the reaper thread.
   - "None" is recorded as such and is never killed.
2. **Ready = `daemon.json` names the daemon this app spawned** (pid and start time equal the captured identity, or our pid with start time 0) and it is live. A stale record never matches.
3. **Launch admission**: one leaf lock in the start entry (ADR-0442) guards a `closed` flag, the number of launch calls in flight and the spawned, not-yet-published identities. Right before the platform launch call a start re-checks `closed` and counts up in one locked step (closed → it spawns nothing, "the app is quitting"); when the launch returns one locked step records the identity and counts down. Every start passes it — the launch start and its retries, the tray Start worker, request starts. An identity leaves the list when `daemon.json` names it, the link attaches to it, or the process is gone. A launch call pending after 10 s logs a warning; there is no cutoff.
4. **Quit**, after setting the exiting flag (ADR-0443), on the main thread:
   1. Close admission; if launch calls are in flight, wait until the count is zero — no fixed cutoff.
   2. Re-read `daemon.json` for each recorded not-published identity still alive: it names the identity → published, no kill (step 3 stops it); it does not — another daemon, no file, an empty or unparseable file → kill it with `terminate_if_same(pid, start time)` and one log line; a real I/O error reading it → no kill.
   3. Stop the live daemon `daemon.json` names with the `Exit` plan: graceful within 3 s + 1 s; if it is still alive at the graceful bound, or the stop request could not be delivered, run the `User` plan's identity-checked kill — only the identity resolved at flight start, never with `start_time == 0`, never on a `NoTarget` outcome (a newer daemon included). A Quit that joins a running `User` stop kills the joined flight's identity at Quit's own bound with the same checks, reserving time for the kill inside the 4 s. **Unix keeps "never kills" for this step** until a real-process test pins what happens to agents after a daemon kill.
5. **Removed**: `START_WAIT_CUTOFF` and its derivation from the `Exit` grace and `DIAL_RESERVE`, the earlier "creation time not earlier than a pre-launch instant" identity rule, and the residual "a daemon published after the cutoff outlives the app".
6. **Accepted residuals** (user decision 2026-12-03, keep this design):
   - (a) Windows pid reuse by the same exe: while WMI `Create` is still pending, our new daemon exits and another Engram daemon takes its pid — the image and creation-time checks cannot tell them apart (Bazel accepts the same class).
   - (b) Publication between step 2's re-read and the terminate: the daemon has started no agents (F14) and no client has its port and token yet, so the outcome is the abrupt exit of an empty daemon whose record names a dead pid.
   - (c) WMI failing on its own return after creating the process: no identity, so a Quit before it publishes leaves it running.

## Rejected alternatives
- **A fixed start-wait cutoff** (`START_WAIT_CUTOFF`, +1.5 s, derived from the `Exit` grace and `DIAL_RESERVE`). It left the residual "a daemon published after the cutoff outlives the app". The user objected to it as a magic number relying on luck (S2-D6 — recorded as a paraphrase in the decisions file; the verbatim words are not recorded). weak — rejected directly by the user.
- **A "stop marker"** (the app writes "stop" for a starting daemon to read). A convention check found no established precedent — Gradle's `DaemonStopEvent` is a record written after a stop, Kotlin's alive flag tracks client liveness; after the check the user kept the pid-kill design with its residuals (S2-D6 follow-up — no verbatim words recorded). weak — rejected directly by the user.
- **Keep "`Exit` never kills"** for a ready daemon. A daemon whose stop request was not delivered keeps running after Quit; one that is hung never ends. The user chose the kill at the bound — 「ㅇㅇ 그렇게해」 — after being told Windows agents end with the daemon's Job either way (S2-D7). weak — rejected directly by the user.
- **Kill at the `Exit` bound on unix now.** A killed daemon runs no drop, so whether unix agent process groups are signalled is not verified (TRD F16); unix waits for a real-process test. Basis = code (the unverified path is the agent group's drop).

## Rationale
- User decisions 2026-12-03 (TRD §16): S2-D6 (identity captured at spawn; published → graceful; spawned and not published → identity-checked kill; launch call in flight → wait; cutoff removed; follow-up after the Bazel convention check: keep this design and its residuals) and S2-D7 (「ㅇㅇ 그렇게해」 — kill at the `Exit` bound with the `User` plan's checks; unix never kills until tested).
- Precedent: Bazel kills a server it cannot reach by pid after checking the process start time against a recorded value (`src/main/cpp/blaze.cc`, `blaze_util_windows.cc` — start time vs `server/server.starttime`, then `TerminateProcess`), residual (a) included; the Ollama app keeps the server handle from spawn (terminate, then kill after 5 s); SyncTrayzor ignores a stop unless the process runs, then kills it (2 s).
- Main decisions M19, M24, M25.
- Code facts TRD §2 F12, F13, F14, F16; `platform::process::terminate_if_same`.
- PRD+TRD review passed with holds (`cb15d5d1`); S2-D7 decided (`a8df2d05`).

## Consequences / invariants
- **A kill always uses an identity captured by this app or resolved at flight start, never "none" and never `start_time == 0`.** A kill path without the identity check can end someone else's process.
- No start spawns after Quit closed admission; a start path that bypasses the start entry escapes this and can leave a daemon running after Quit.
- ADR-0350 decision 3 and its Consequences ("`Exit` never kills") and ADR-0352 decision 3 now read: `Exit` kills a not-yet-published daemon this app spawned, and, on Windows, at its bound, a ready daemon that did not stop or could not be reached — with the identity checks above.
- ADR-0430 decision 2: the unix detached launch also reads the child's start time before the reaper takes it and returns the identity.
- `quit_app` still blocks the main thread up to the `Exit` bound, plus the wait for an in-flight launch call (no cutoff); a relaunch during it shows nothing (ADR-0443).
- Whether 3 s is enough with agents running is measured before release (TRD §14 G14); if not, the bound is raised (Ollama 5 s, SyncTrayzor 2 s, `docker stop` 10 s).
- Acceptance: Quit right after a launch start, or after a tray 「Start daemon」, leaves no daemon this app started; the app log names the graceful stop or the identity-checked end (PRD AC12).
- Code: platform `spawn.rs` · `spawn/wmi.rs` (identity), `discovery/mod.rs` (launch reports identity and in-flight), the start entry (admission), `daemon_client/shutdown.rs` (`Exit` kill), `tray/actions.rs` `quit_app`.

# ADR-0480: What S52.5 U3 coding settled in the births record and the sweep

- Status: Accepted (2026-12-09, basis: S52.5 unit U3 code review — deep, Claude lead + Claude risk-axis (kill correctness) + Codex, 4 fix rounds; Claude reviewers PASS, the sweep timing-edge class held for the user (`docs/tracking.md` T-172 item 12); QA full regression, the claude lane, the real-process Job lane and a GUI cancel scene PASS apart from the listed known failure)
- Related: ADR-0475 (decisions 14, 15) · ADR-0478 · ADR-0479 · ADR-0262 · ADR-0430

## Context
U3 moved the births record out of the claude hook-leftover cleaner into `acp/births.rs`, added the sweep (`acp/sweep.rs`) and wired the cancel-hold timeline of ADR-0475 decision 14 into the link. Review rounds turned on who may be killed and when cleanup counts as confirmed; the rules below are what later units and U7's removal of the claude path must keep.

## Decision
1. **One window per prompt.** The record starts after a fence, and `T_W` is read after the fence, right before the record starts (TRD §7.3). Every member — recorded or listed — is turn-born only when its creation time is in [`T_W`, close). The close is the response's arrival, read inside the section that publishes it (sweep slot → watch lock, under the state lock). An unreadable clock or creation time makes the window unproven; the kill point and kill on arrival then kill nothing.
2. **Kills re-read the window.** The kill point, kill on arrival and every pass re-read the exempt set and the window right before a kill decision; a close that landed meanwhile costs one more pass, never a kill against a stale window.
3. **CLI identity is strict, and lookalikes are never killed on classification alone.** A native CLI matches by image and command line; a script CLI by Node's image and the script as the first non-option argument (value-taking Node options consume their value; `-e`/`-p` mean no script). In an adapter launch, a CLI lookalike or a `cmd.exe` naming the CLI whose parent is unknown or gone is unproven (tree replacement), and unproven propagates to every descendant.
4. **The timeline after a cancel.** Kill point at the response or 3 s; escalation passes from 5 s bounded at 7 s; at 7 s anything alive or unproven replaces the tree at once; a barrier after a response before 7 s is bounded at 7 s. After a clean 7 s check, kill passes ("patrol") run until cancel + 10 s, and at cancel + 10 s one no-kill pass decides: nothing turn-born alive → confirmed (kill on arrival goes on until the hold closes); otherwise terminal teardown (TRD §7.2's 10 s row).
5. **Replacement deadlines are absolute instants on the link clock**, computed before the terminate: cancel + 10 s for a replacement before the deadline; a late barrier's replacement gets its own `RESTART_CONFIRM_WAIT` from its start. A confirmation that returns at or past its deadline does not count.
6. **A turn-born member pinned without terminate rights is unproven** at once (TRD §7.3 step 5); an exempt member with an unreadable creation time at ready makes that generation's windows unproven.
7. **The births port gets a wake** (`BirthPort::wake` in the platform crate) so a fence does not wait out the listener's 500 ms read; the claude leftover cleaner's listener rounds are now contained (a panic latches the port instead of aborting).

## Rejected alternatives
- Recorded births with no `T_W` lower bound — a not-quiet fence put earlier births into the record and a cancel killed them (review). [review]
- Reading `T_W` before the fence — births during the fence, before the prompt was written, counted as turn-born (review). [review]
- A final pass at 10 s that runs past the deadline (to 13 s) — breaks TRD §7.2's 10 s rule (review). [review]
- Passing the replacement a remaining duration — it restarted after the terminate and authorized confirmations past the deadline (review). [review]
- Matching a script CLI by its path in any argument — a tool given the script path as an argument was exempted (review). [review]

## Rationale
Each decision closed a review finding with a concrete process tree or timing. QA: full regression (7862 workspace tests), the claude lane, the Job lane (known failure only), mutations on the window bound and the lookalike rule caught, and a GUI cancel of a running `ping` tool that was cleaned up within a second.

## Consequences / invariants
- U4 fills `ChatLaunch.roles` from the harness (adapter launches) so role exemption applies.
- U7 moves the remaining record/listener tests from `leftover.rs` into `births.rs` when the claude path goes.
- `crates/engram-dashboard-agent/src/acp/tests.rs` is on platform gate 4's test-branch list (per-test `#[cfg(windows)]`).
- The held timing edges are in `docs/tracking.md` T-172 item 12.

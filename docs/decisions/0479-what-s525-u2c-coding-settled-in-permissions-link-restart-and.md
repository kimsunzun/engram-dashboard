# ADR-0479: What S52.5 U2c coding settled in permissions, link restart and panic recovery

- Status: Accepted (2026-12-09, basis: S52.5 unit U2c code review — deep, Claude lead + Claude risk-axis (fault injection) + Codex, 2 fix rounds; Claude reviewers PASS, the restart-transition and resource-policy classes held for the user (`docs/tracking.md` T-172 items 10–11); QA full regression and the real-process Job lane PASS apart from the listed known failure)
- Related: ADR-0475 (decisions 16–19) · ADR-0478 · ADR-0292 · ADR-0241 · ADR-0430

## Context
U2c added permission requests (`acp/permission.rs`, the guest-call worker lane, the guest-input screen), the link restart of ADR-0475 decision 16 and the panic recovery of decision 17, on top of the U2b link (ADR-0478). Review found that the link's end and a restart could race and leave a replacement adapter alive; the rules below close that and must hold for U3 (sweep, escalation) and U4 (manager wiring).

## Decision
1. **The pump never finishes while a restart runs.** The pump decides its end under the state lock and sets `ending` only when no restart is running; every end path (EOF, panic recovery, teardown) waits for a running restart to leave before `finish`. Restart steps 1 and 3 and the publish of a new generation refuse once `closed`, `ending` or retiring is set.
2. **A restart that does not succeed ends what it holds.** It terminates and confirms the old group it took and any group it published before it clears `restarting`; a panic inside the restart steps is caught inside `restart()`, runs the terminal teardown, ends the held groups and only then clears `restarting`. A pump panic terminates and confirms the group itself.
3. **An empty group slot counts as confirmed.** Every taker (a restart, `end_held`, the pump after a panic) terminates and confirms what it takes.
4. **Generations filter everything.** Answers, permission admission and settlement, updates, responses, worker jobs, writes and the unusable-request-id branch check the generation; a failed write of the current generation ends the link even mid-restart, an older generation's failure is ignored.
5. **A restart re-checks the attach report and the 12 s budget under lane → state** before it switches to Ready (as the first start does), and `drop_replay` holds the load request's id and is cleared on the pump when that answer arrives.
6. **Permission settlement is keyed by (generation, id, admission number)**, so a late guest answer can never settle a later request that reuses the id; the deadline (receipt + 5 s on the link clock) is checked inside the same locked step.
7. **Permission replies are charged at admission.** Each entry's worst-case reply size counts against the 1 MiB backlog; the reserve of 32 is counted until the answer is written; an option id over 1 KiB is treated as not offered.
8. **A prompt the restart cut ends its list item** as `Dropped{Interrupted}` when it was never handed over, so the waiting list empties and mail flows.
9. **The restart confirmation runs on the link clock**; the teardown's 2 s wait for the adapter to exit stays real time.
10. **`McpAttachWatch::bound` must answer at once from memory** — the handshake and a restart call it on the hold thread and the pump waits for a running restart.
11. **With no guest override, a permission request gets the host default** (the first allow option); `HarnessCallError::Unavailable` maps to "busy" and `Refused` to "trapped"; a request with an id that is already open gets -32600; a restart does not call the session-id sink again.

## Rejected alternatives
- Letting the pump finish on its own EOF while a restart runs — a published replacement was left alive with the session released (review). [review]
- Settling permissions by (generation, id) only — a reused id after expiry could be authorized by a stale guest answer (review). [review]
- Clearing `drop_replay` on the hold thread — live updates after the load answer were dropped as history (review). [review]
- Ignoring every write failure during a restart — a replacement that closes stdin went Ready with its permission answer lost (review). [review]

## Rationale
Each decision closed a review finding with a triggering interleaving. QA: full regression (7804 workspace tests) and the real-process Job lane green apart from the listed known failure; mutations on the permission deadline check and the generation comparison in `write_failed` were caught.

## Consequences / invariants
- U3 plugs the sweep into `turn::barrier_before_next_prompt`, the 5 / 7 / 10 s escalation into the hold (calling `session::restart`), restart step 5 and the pinned CLI into `confirm_gone`.
- U4 implements `LinkGuest` and `McpAttachWatch` (non-blocking) and wires the manager.
- The POSIX confirmation (group ended + root reaped + pinned CLI exited) amends ADR-0430 in U7.
- The held classes are in `docs/tracking.md` T-172.

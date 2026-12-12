# ADR-0504: What S52.5 U6 settled in the Preparing flow: opener tickets, stop and delete order, the runtime failure record and the connection marker

- Status: Accepted (2026-12-13, basis: S52.5 unit U6 code review — deep: Claude lead + Claude risk-axis (pending settlement concurrency and lifetime) PASS, Codex PASS after four fix rounds on U6a and three on U6b; one Codex finding held for the user (docs/tracking.md T-172 item 19))
- Related: ADR-0475 · ADR-0202 · ADR-0005 · ADR-0006 · ADR-0172 · ADR-0148 · ADR-0149 · ADR-0501

## Context
U6 replaces the interim of ADR-0501 (a chat launch whose adapter runtime is not ready fails at once with "still being installed") with the Preparing flow ADR-0475 decided: the agent waits as a pending row and opens when its runtime is ready. Review found that the design's single-section settlement still left races around who settles an entry (two openers of one epoch after a refused delete save), stop versus delete, stop versus the next ordinary start, and which failure record a successful open clears.

## Decision
1. **Every opening carries a ticket.** `Phase::Opening { cancelled, ticket }`; every opener settlement and its publication check the ticket. A publication whose entry is gone or held by another opening is withheld (`Withheld::Superseded`), and an opener whose publication was withheld settles nothing more.
2. **A stop wins over a delete mark,** so a refused delete save cannot undo an acknowledged stop. A stop of a pending agent leaves a tombstone so a repeated stop answers `Ok`; an ordinary launch clears it in the same pending-lock step that takes its reservation (`reserve_ordinary_launch`), so a stop during that launch answers for the launch.
3. **The pending row is built inside the insert section,** after checking under the pending lock that the profile still exists and shutdown has not started.
4. **A pending Fresh open retires the stored conversation handle only after it publishes;** a withheld or stopped open leaves the handle as it was.
5. **Failure records.** A failure before publication is `RuntimeFailed` with a reason that is masked, control-escaped and cut to 1 KiB at a character boundary (`last_failure_reason`, memory only, epoch-scoped). A pending open that publishes with a Ready verdict, or a link-less pending Resume that started, clears only `RuntimeFailed` for its epoch; a link-less pending Fresh open clears like the ordinary Fresh start (ADR-0202). Other failure kinds keep ADR-0202 behaviour. A Waiting entry whose adapter fails is judged on the adapter its profile names now (re-keyed if it changed).
6. **Events on a pending failure** go out as `Failed` (entry epoch), then the profile list, then the agent list; `StatusSink::profiles_changed` is forwarded by every production decorator.
7. **Runtime messages carry the shell's connection marker.** The `runtime-changed` push is `{ socket_epoch, snapshot }` and every bus `CommandReply` carries `socket_epoch` beside `reply`; the frontend keeps a (marker, revision) floor like usage snapshots.
8. **One absence cover for every renderer.** `SlotAbsenceCover` (progress panel while Preparing and connected, failure panel for a `RuntimeFailed` profile, else the veil) is drawn by the rich, terminal and DOM slots, so a kept view (ADR-0148/0149) shows the reason and the start action; input is off from the Preparing status itself; a panel keeps polling `runtime.status` every 5 s until an answer from the current connection arrives.
9. **LLM text:** `agent.list` state is `live | sleeping | preparing` with a separate `failed` field; `agent.spawn` and `agent.spawnInto` answer `runtime { plugin, adapter }` (spawn also revision and state); the WS `Spawned` reply carries `Preparing { plugin, adapter }` only.

## Rejected alternatives
- Identifying an opener by its epoch — after a refused delete save the scan re-opens the same entry with the same epoch, so the old opener settled the new one (review, three reviewers). [review]
- Checking the delete mark before the stop — a refused delete save restored the entry to Waiting and lost an acknowledged stop (review). [review]
- Answering an already-stopped agent only while no launch reservation is held — a cancelled opener keeps its reservation while it unwinds, so a second stop would lose its `Ok` (code). [code]
- Clearing every failure kind on a pending Ready — a stale record of another kind is ADR-0202 evidence the pending path has no early-exit check for (review). [review]
- A failure-panel branch in `LayoutLeaf` — when a slot kept its view the renderer is already mounted, so a leaf branch either unmounts it (losing the kept screen) or draws a second cover over the renderer's veil (code). [code]
- `asleep (failed: <reason>)` as the `agent.list` state text (the TRD's wording) — consumers compare `state ==`; a separate field keeps them working. weak — held for the user (T-172 item 19). [code]

## Rationale
The races were found by reading (Claude risk-axis and Codex) and each fix has a deterministic test driven by `PendingPoint` hooks that fails when the fix is reverted (mutation-checked). QA results are in the unit's commit message.

## Consequences / invariants
- Lock order gains pending → reservation table (`reserve_ordinary_launch`); the reservation table is never held while taking the pending lock (header of `pending_launch.rs`).
- Settlement may wait behind a profile save while holding the pending lock (the profile mutex is held across the disk save); held for the user (T-172 item 19).
- A link-less pending Resume skips the ordinary early-exit check, so an early exit there is not recorded as a launch failure.

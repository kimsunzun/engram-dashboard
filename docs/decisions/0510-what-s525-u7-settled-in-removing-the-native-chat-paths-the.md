# ADR-0510: What S52.5 U7 settled in removing the native chat paths: the test stand-in harness, the rehosted daemon bins and what stays producer-less

- Status: Accepted (2026-12-13, basis: S52.5 unit U7 code review — deep: Claude lead + Claude risk-axis (regression by removal) PASS, Codex PASS after four closure rounds)
- Related: ADR-0475 · ADR-0501 · ADR-0504 · ADR-0231 · ADR-0286 · ADR-0438 · ADR-0439

## Context
With chat on ACP (ADR-0501) and the Preparing flow (ADR-0504), the native claude stream-json and codex app-server chat paths had no production user. Removing them (about 56k lines) showed that 165 tests outside the removal set used the native harnesses only as a vehicle, two daemon bins could no longer launch anything, and some kept code lost its only tests or its only producer.

## Decision
1. **Removed:** `backend/claude/`, `backend/codex/`, the native registrations in `backend/native.rs` (Program only remains), `transport/stdio.rs`, plugin-host `RoutedHarness`, and the code whose only user they were (the transcript seed, the single-event unobserved door, the native usage gate and decoder trait, `InputEncoder::encode` and the input echo, the `MidTurnPolicy::SessionClassified` path, `DeliveryAck`, `OnWritten` / `InputQueue::push_with`, `usage::normalize`). Terminal mode (PTY) and ACP chat are unchanged: input bytes were already passed through unencoded for both.
2. **Tests that used the natives as a vehicle run on one stand-in harness** (`backend/stand_in.rs`, `StandInHarnesses`), compiled only under `test`, `test-support` or `test-harness`, answering the ids claude and codex because those tests check the creation doors and wire wording for those ids; tests whose promise was the removed path itself went with it. The daemon's test-server doors that use it need `test-support` and `test-harness` together, so `test-support` stays empty (ADR-0286).
3. **Tests of kept code moved, not deleted:** the 17 birth-record tests now live with `acp/births.rs`; the `OutputCore::finish` rule (no drain doorbell, the pending entry forgotten — ADR-0231) has its own test; the pre-upgrade migration scenes create the conversation with the real CLI directly and then reopen it over ACP by `session/load`.
4. **The daemon bins `saturation-pilot` and `roundtrip-smoke` run on the built-in plugin registry** through one shared helper (`bin/shared/harness_wiring.rs`) and count a turn as done on ACP `TurnEnd`; a `TurnEnd` that is not `Completed` is a failed turn.
5. **Kept producer-less on purpose:** the wire variants `MessageDone`, `Structured{interrupted}` and `AckUnavailable` (protocol shape; removing them is a protocol change), and `console_command` (still used by a daemon bin).
6. **Held for the user, not done here:** the ADR supersessions and amendments TRD §14.2 lists, and the qa binding's claude/codex lane rows that still name deleted targets.

## Rejected alternatives
- Rehosting every vehicle test onto a neutral fake id — almost all of them check behaviour keyed by the claude and codex ids (creation doors, wire words), so a neutral id would have changed what they test (code). [code]
- Deleting the two daemon bins — the pilot would strand a 2,308-line experiment module and need CI, Cargo and release-script edits, while rehosting took about 90 lines (code). [code]
- Lowering the thread count for the roundtrip-smoke bin tests — the failures came from one shared plugin registry hitting the plugin's 4-call busy limit (ADR-0438/0439); one registry per test removes the cause (measured: 5 runs at 16 threads, 0 failures). [measured]

## Rationale
The removal changed no runtime path the reviewers could trace (ACP chat, PTY terminal, Preparing, the sweep, mail, usage); each removed symbol's remaining callers were checked with rg. QA results are in the unit's commit message.

## Consequences / invariants
- A new test that needs a claude- or codex-shaped harness uses `StandInHarnesses`; it is never registered in production.
- Every built-in claude/codex settings or launch question goes through the built-in plugin, which refuses calls past 4 at once (ADR-0439 fail-fast); a burst of settings calls can fail a launch check with `agent-harness-unavailable` (open for the user, docs/tracking.md T-262 item 20).

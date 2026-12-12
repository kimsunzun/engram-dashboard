# ADR-0491: Launch notices: delivery mode per caller, recorded on reply or on the popup's acknowledgement

- Status: Accepted (2026-12-10, basis: user decisions 2026-12-10 on notice timing (research `docs/research/launch-notice-timing-and-keep-both-suffix-2026-12-10.md`) · TRD review passed at `53398e92` (full, 6 rounds, cross-family rounds 2 to 5 shaped the delivery modes)) · partly replaced by ADR-0502 (decision 1, acknowledged when first displayed with a token)
- Related: Amends ADR-0341 (decision 5 when a notice set counts as shown) · TRD `docs/process/S25-preset-library/trd.md` 1-8 · 1-10 「Display」 · 5-4 steps 11 (2) and 13 ④ · PRD R58 · SD46 · ADR-0341 decision 5 (once per agent) · ADR-0420 (run notices stay outside the fingerprint) · ADR-0348 (one creation body) · Amended by ADR-0502 (decision 1, acknowledged when first displayed with a token)

## Context
ADR-0341 decision 5 says notices are shown once per agent; a changed omission set is shown again. The daemon implements it with a notice fingerprint per agent. Today the manager records the fingerprint inside the activation (`manager.rs` `deliver_notices`, on `NoticeDelivery::Delivered`), before the daemon enqueues the reply (`connection_core.rs`). That is fine for callers that read the reply (bus, CLI), but a launching window that closes or loses its link during the activation would consume a notice nobody saw. The screen has no popup yet (the TRD's own step 11 note: turning delivery on before anything shows the notices marks them shown and they never appear again; the `connection_core.rs` TODO says the same). `SpawnByCwd` has two callers that need different behaviour but both send `deliver_notices: true`: the shell bus `agent.spawnInto` (`OwnedSpawner`) and the Tauri `spawn_into`.

## Decision
1. **A notice set is recorded as shown by who actually saw it.** Reply-based callers (bus `agent.spawn`, the CLI, the shell bus `agent.spawnInto`) keep recording on the reply. Popup-based callers (the webview double-click through WS `SpawnProfile` and `Spawn`, and the Tauri `spawn_into`) record only when the popup accepts the set into its display queue and sends the idempotent bus command `agent.noticesShown {agentId, fingerprint}` (name placeholder). A repeat is a no-op; a token for a set that is no longer the agent's latest is ignored.
2. **`SpawnByCwd` carries an explicit delivery mode instead of the boolean**: `delivery: reply-recorded | popup-acknowledged | withheld` (an enum, names at implementation). It replaces `deliver_notices` in the wire field (`AgentCommand::SpawnByCwd`), the daemon selector (`connection_core.rs` `delivery_for`) and the shell adapter (`DaemonSpawner` in `src-tauri/src/commands/layout.rs`). `OwnedSpawner` sends reply-recorded; the Tauri `spawn_into` sends popup-acknowledged from step 13 ④ and withheld before. WS `SpawnProfile` and `Spawn` come only from the screen and use popup-acknowledged.
3. **The direct webview sender** `ProtocolClient.spawnAgent` omits the field on v11 (withheld, as today). From v12 it sends `delivery: popup-acknowledged`, resolves the fingerprint token and the changed flag with its answer and hands them to the popup handler like the Tauri path.
4. **`Spawn` answers `Spawned`** (not `Ack`) with its notices, the set's fingerprint token and a flag saying whether the agent's fingerprint changed, independent of the listed notices.
5. **A changed empty set** (X to empty): the screen sends the acknowledgement without showing a popup, so a later X shows again (PRD R58).
6. **Flip timing.** Step 11 lands the readers with delivery withheld and changes no wire, so `PROTOCOL_VERSION` stays 11. The flip (delivery enum, `Spawn` to `Spawned`, recording on acknowledgement) and the version bump **11 to 12** land in the same commit as the popup, step 13 ④.
7. **The popup** (PRD R58 · SD46): warning level, titled "Launch notice - <agent>", bottom right in a minimal column host built for it, 12 s auto-hide (VS Code warning `PURGE_TIMEOUT`), the timer held while hovered or keyboard-focused and a full 12 s again after, × and Esc close it, no length scaling. It is re-readable in the agent slot's ⚠ rows, the launch note and the daemon log. Run notices outside the fingerprint (ADR-0420) are unchanged.

## Rejected alternatives
- **Keep recording on the reply for every caller** — a launching window that closes or loses its link mid-activation consumes a notice nobody saw. Grounds: `code` (`manager.rs` `deliver_notices` runs before the reply is enqueued in `connection_core.rs`) and `review` (cross-family round 2).
- **Keep the boolean `deliver_notices`** — both `SpawnByCwd` callers would send the same `true` though one records on the reply and the other must wait for the popup. Grounds: `code` (the two senders named above; cross-family rounds 3 and 4).
- **Turn delivery on in step 11, before a popup exists** — the set is marked shown and, being once per agent, never shown. Grounds: `code` (the `connection_core.rs` TODO) and `review`.
- **Keep `PROTOCOL_VERSION` 11 across the flip** — the mixed pairs fail silently: an old daemon answers `Spawn` with `Ack` and does not know `agent.noticesShown`; a new daemon behind an old shell never receives an acknowledgement and shows the set on every launch. The version doc's criterion is silent malfunction. Grounds: `measured` (the `discovery` test `version_mismatch_live_daemon_errors_without_spawn` shows a stale daemon takes the mismatch path instead of being spoken to) and `code` (`link/auth.rs` `check_text`, `link/dialer.rs`).
- **Skip the acknowledgement for an empty set** — the stored fingerprint would stay X, and a later X would not show again (PRD R58 broken). Grounds: `review` (round 3).
- **Popup timing values (12 s, hover pause, once per bundle)** — the user delegated the rule to main: 「저쪽룰은 너가 리서치해서 알아서 나중에 하고」 (2026-12-10). Grounds: `review` (research doc cited in basis; VS Code `PURGE_TIMEOUT` 12 s). Not a user decision, so it may be revisited.

## Rationale
- Recording at the point where a person demonstrably saw the notice (popup accepted it) is the only way to keep "once per agent" true when the reply can be lost.
- The explicit enum makes each caller's contract visible in the wire and removes a boolean that two different callers had to share.
- Sending the changed flag with the reply lets the screen acknowledge an emptied set with no UI.
- Review: TRD review passed 2026-12-10, full, lead Claude plus cross-family codex, rounds 2 to 5 covering the acknowledgement, the delivery modes, the empty set and the direct webview sender.

## Consequences / invariants
- ADR-0341 decision 5 keeps "once per agent"; only the point at which a set counts as shown changes for popup-based callers.
- Tests pin both routes: the shell test `only_the_bus_spawner_asks_for_notice_delivery` becomes a pin of the two modes, daemon tests check that reply-recorded records on the reply while popup-acknowledged records only on `agent.noticesShown`, and the `protocolClient.test.ts` wire line pins the mode.
- The agent catalog gets `agent.noticesShown` (idempotent) with an `engram help` line and regenerated bindings.
- The popup host has one seam, the registration of a column item with its order, where the ADR-0452 background-work popup joins after the S52 merge.
- If a parallel branch (S52) bumps the protocol first, the flip adds 1 on top at merge.

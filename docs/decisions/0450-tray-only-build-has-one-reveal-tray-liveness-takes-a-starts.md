# ADR-0450: Tray-only build has one reveal; tray liveness takes a start's find and orders facts by read time; visibility comes from completed shows

- Status: Accepted (2026-12-04, basis: code · review · measured)
- Related: Amends ADR-0443 (decision 3 reveal modes and decision 5 pending show) · Amends ADR-0444 (decisions 3 7 and 8 tray liveness inputs) · ADR-0447 · TRD `docs/process/S53-tray-only-launch/trd.md` §5-3 · §9-1 · §16 · `src-tauri/src/ui_host.rs` · `src-tauri/src/tray/core.rs` · `src-tauri/src/tray/actions.rs` · `src-tauri/src/daemon_client/op.rs`

## Context
S53 coding (U4–U7, 2026-12-04) settled three points that ADR-0443 and ADR-0444 describe differently.
- ADR-0447 replaced the hidden materialize, so nothing builds the UI hidden any more; ADR-0443 decision 3 still names two reveals (`Launch`, `Hidden`) and decision 5 a pending show during a `Hidden` build.
- ADR-0444 decision 7 routes a tray failure by "a visible window" taken from the usage-interest marks. A `Launch` build marks windows visible before first paint, so a failure before first paint would be routed to a band nobody sees (review hold carried in tracking T-160).
- The GUI QA of 2026-12-04 measured the tray daemon item going Starting → **Start (enabled)** → Stop: about 2.6 s after a band Reconnect start, 11 ms on a hidden boot. The start ended at "daemon found" while tray liveness stayed down until the next 3 s probe. ADR-0444 decisions 3 and 8 give tray liveness only the probe and the stop-end push.

## Decision
1. **The UI build has one reveal.** `build_ui` takes no reveal parameter; every build reveals like a launch (main held for first paint). ADR-0443 decision 3's `Reveal::Hidden` and decision 5's pending show of a `Hidden` build no longer exist; decision 5's main rule (requests during a build get no special handling) stands.
2. **A start's find reaches tray liveness.** A start that found its daemon publishes the find (with the daemon identity) in the operation watch before its start token drops; the tray's op-watch thread marks that daemon alive before it renders. A render that sees `Idle` with a find newer than the last applied one shows the daemon alive. The item therefore goes Starting → Stop with no clickable Start between.
3. **Tray liveness facts are ordered by when they were read.** Probes are stamped before they read `daemon.json`, finds when published, stop ends when produced (`Stopping::end`); an older fact never replaces a newer shown one. The stop-end push (ADR-0444 decision 8) and down reports stay unblocked. All liveness writes go through one reducer.
4. **"A window is visible" for tray failure routing comes from a record of completed shows** (`ShownWindows`): a window enters only after its show happened and leaves on hide or close. Usage marks no longer feed it. ADR-0444 decision 7's rule a otherwise stands.

## Rejected alternatives
- **Keep the usage marks as the visibility source.** A `Launch` build marks windows visible before first paint, so a failure in that span opens no box and lands in a band nobody sees. Basis = code; review hold (T-160).
- **A liveness revision counter instead of read times.** The find is published in `daemon_client/op.rs`, which cannot see the tray's state, so a counter would need a second channel; one read-time key covers probes, finds and stop ends. Basis = code.
- **Hold `Starting` until the link reports connected.** It ties the tray item to the link's timing and still needs the identity for the stop-end match; the find already carries it. Basis = code.

## Rationale
- Measured: the GUI QA of 2026-12-04 (release build) showed the enabled Start; after the change, hidden boot and band Reconnect render Starting → Stop.
- Review: a deep review over three rounds (Claude lead and risk axis, GPT codex) found the stale-probe, stale-find and late-stamped stop-end orderings that decision 3 closes.

## Consequences / invariants
- Accepted residuals (comment at `tray::actions::Liveness::observe`): equal instants count as in order; a find is stamped after its search read the record; with no op-watch thread no find or stop end reaches the tray. Each heals at the next probe (≤3 s), and a click in that span is harmless (Start attaches to a running daemon; Stop with no daemon ends `no_target`).
- A hidden boot still shows an enabled Start for about 40 ms before the launch start begins (the tray is built first) — out of scope here.
- Any new writer of tray liveness goes through the reducer and carries its read time; any new show/hide/close path that makes a window visible feeds `ShownWindows` (a source-scan test pins the feed sites).
- A daemon found by a start and then stopped is matched by the stop end through the find's identity.

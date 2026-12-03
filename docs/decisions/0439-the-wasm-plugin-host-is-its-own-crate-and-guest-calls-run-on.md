# ADR-0439: The wasm plugin host is its own crate, and guest calls run on a per-plugin thread with no blocking WASI, handle-checked file imports and fail-closed busy answers

- Status: Accepted (2026-12-03, basis: S52 parent TRD `docs/process/S52-agent-harness-plugins/trd.md` v9 — S52.2 delta review full (Claude lead, Codex cross-family) PASS after 5 rounds at 1a71edfc; `wasmtime-wasi` 51.0.0 manifest read from the registry) · partly replaced by ADR-0440 (decision 5 file import check)
- Related: Amends ADR-0436 (decision 4 host placement) · Amends ADR-0438 (decisions 4 and 5 file check and fallbacks) · ADR-0282 (platform gate 7) · ADR-0155 (command declarations) · ADR-0266 (OS code in platform) · ADR-0311 (asset-library dependency ceiling) · Amended by ADR-0440 (decision 5 file import check)

## Context
ADR-0436 decision 4 kept the WASM runtime, host functions and the registry in the agent crate. `wasmtime-wasi` 51.0.0 depends on `tokio` (`rt`, `time`) and `futures` unconditionally, and its sync bindings `block_on` a tokio runtime. CI platform gate 7 (ADR-0282) requires the agent crate's normal graph to hold no `tokio`, `mio` or `futures-util`, so the host cannot live there. The review of the move also found that the daemon keeps one command table built from one crate's declarations, that the sync bindings panic on a tokio worker thread, that epoch and fuel do not interrupt a host wait, and that a path checked and then reopened can be swapped by a junction.

## Decision
1. **Own crate.** The wasm host (manifest parser, folder scan, wasmtime host, `PluginHarness`, `HarnessRegistry`) lives in `engram-dashboard-plugin-host`, Tauri-free, depending on `agent-harness-api`, `base` and `platform` (from S52.3 also the agent crate). The agent crate stays free of an async runtime and reaches the registry only through a port it defines; the daemon adapts the registry to that port. The asset library reads it through the same port.
2. **`harness.list`** is declared in the agent crate over that port, so the daemon keeps one command table and one catalog version.
3. **Per-plugin thread.** Guest calls run on a thread the plugin-host crate owns per plugin, never on the caller's thread. At most 4 callers wait per plugin (more get a busy error); each request carries the caller's deadline; the per-call wall-clock cap is the shorter of 5 s and the caller's remaining budget; the caller's wait for the reply ends at its deadline. A trap drops the plugin's `Store`; the next call builds a new one from the cached `InstancePre`. A lookup returns an owned handle, and no registry lock is held while waiting on a plugin thread.
4. **No blocking WASI.** The guest gets an empty environment, random, clock reads and bounded discarding stdout/stderr sinks; anything that waits (`wasi:io/poll`, clock subscriptions, blocking reads) is a trap; every other import is `wasmtime-wasi`'s unreachable implementation or a trap. Host-side WASI allocations are capped.
5. **Handle-checked file imports** (amends ADR-0438 decision 4's canonicalised-path check): the platform crate opens the file or directory, takes the final path from the opened handle, refuses it under the Engram data folder (own plugin folder allowed) and reads through that same handle.
6. **Busy and late answers** (amends ADR-0438 decision 5): busy refusals and caller-deadline expiries do not count toward disabling; usage gives no data, launch-side calls fail, and the `permission-answer` of a harness that overrides it fails closed. A harness without the override keeps the host default; a disabled plugin keeps ADR-0438's defaults.

## Rejected alternatives
- Keep the host in the agent crate with `wasmtime` without default features and a hand-written WASI surface (random, clocks, empty environment, a stderr sink, the rest as traps) — the maintenance outweighs keeping one crate (code: the WASI surface a `wasm32-wasip2` std guest imports).
- Relax gate 7 for the agent crate — it guards the synchronous agent crate and, through it, the CLI graph (code: ADR-0282 gate 7).
- Declare `harness.list` in the plugin-host crate — `CommandTable` takes one crate's `COMMAND_SPECS` and `make_daemon_table` wraps the agent table, so a second declaring crate needs a new table API and a catalog-version rule (code, review).
- Run guest calls on the caller's thread with `spawn_blocking` — the agent crate (ACP bridge) cannot use it, and a call on a tokio worker panics in `wasmtime-wasi`'s `in_tokio` (code, review).
- Answer a busy `permission-answer` override with the first allow option — it can turn a refusal a healthy plugin would give into an allow (review).

## Rationale
The `wasmtime-wasi` 51.0.0 registry manifest lists `tokio` and `futures` as non-optional; `wasmtime-wasi-io` also depends on `futures`. Two reviewers (Claude lead, Codex cross-family) checked the delta over five rounds; both ended PASS. The cost is one more crate and the per-crate CI gates for it.

## Consequences / invariants
- The agent crate's normal graph keeps 0 async-runtime lines (gate 7); the plugin-host crate is not on that list. Tests that use the real registry live in plugin-host or the daemon (an agent-crate dev-dependency on plugin-host would be a cycle).
- The plugin-host crate joins the per-crate CI gates (dependency ceiling, Tauri-free check, stand-alone tests, crate-name lists of the isolation and release-graph checks).
- The ACP bridge (S52.5) and the runtime store (S52.4) stay in the agent crate and are bounded by gate 7; the ACP wire mapping of a fail-closed permission answer is settled in S52.5.
- The first blocking WASI call starts `wasmtime-wasi`'s process-wide runtime inside the daemon (accepted).

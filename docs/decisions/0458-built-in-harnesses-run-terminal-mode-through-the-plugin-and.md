# ADR-0458: Built-in harnesses run terminal mode through the plugin and chat natively; third-party plugins stay unloaded until trusted

- Status: Accepted (2026-12-06, basis: main's decisions during S52.3b chunk 6 under the user's delegation (「결정은 너 진행하면서 내도 되니깐」), deep code review (Claude lead + Claude trust-axis + Codex))
- Related: ADR-0436 (harnesses as plugin modules), ADR-0441 (harness registry, one id one place per concern), ADR-0453 (third-party trust on an explicit user act), ADR-0438 (secret rule), ADR-0003 · ADR-0004 (core isolation, backend knowledge in backend)

## Context
S52.3b chunk 6 switches the reserved ids `claude` and `codex` from the native harnesses to the built-in wasm plugin (`plugins/builtin-agent-harnesses`). Only terminal mode moves; chat mode stays on the native `chat.legacy` path until ACP (S52.5). The daemon must reach both through one handle per id without naming a harness. Removing `NotYetSupported` would have made third-party plugin harnesses launchable before the ADR-0453 trust store exists (T-165). Third-party modules were also still loaded at daemon start, which ran their `overrides()` before any consent. A release could find its plugins folder through an ancestor search meant for dev builds. The usage service is built before plugin modules load.

## Decision
1. **Per-mode routing lives in plugin-host.** `RoutedHarness` wraps the built-in plugin's harness and the native chat path its manifest's chat table names (`agent::backend::native::legacy_chat`). Methods that take a launch go by its mode (terminal → plugin, chat → native). Mode-independent answers (control and mail axes, resume-failure kind, session-id source, settings view, usage probe) come from the plugin. The turn classifier and input wrapping come from the chat path. The daemon asks the registry for a handle by id and names no harness. A disabled or not-loaded built-in takes the whole id down, chat included (the daemon lookup answers by the plugin state).
2. **Third-party plugins are neither loaded nor launchable until the ADR-0453 trust store exists.** The daemon scans with `Trust::BuiltinOnly`: every admitted non-built-in plugin starts `Disabled("not trusted")` and is never instantiated. `known()` and `get()` answer `HarnessUnavailable::Untrusted` without waiting, `harness.list` shows the row with `selectable=false`. `HarnessRegistry::scan` takes `Trust` explicitly. Only the plugin in `<install>/plugins/builtin-agent-harnesses` may hold the reserved ids.
3. **Install plugins folder order:** `<exe dir>/plugins` when it holds the built-in plugin; otherwise the dev walk-up to the repository, only when the exe is cargo output (a folder between the exe and `<workspace>/target` holds `.fingerprint`); otherwise `<exe dir>/plugins`. A missing built-in plugin logs one warning at start. Releases ship `plugins/builtin-agent-harnesses/{plugin.toml,harnesses.wasm}` (`scripts/build-release.ps1`).
4. **Usage probers come from the registry.** One `PortUsageProbe` per admitted built-in id finds its prober at the first query, waits while the harness is loading up to the query's own deadline, and starts the prober's own timeout after it is found. Until then the cell uses a host default policy (900 s cooldown, 30 s timeout) tied by test to today's probers. The guest's own cooldown is ignored until S52.6.
5. **Answers given while the built-in loads do not stick.** Start-up wiring checks the built-in default settings without waiting. A settings verdict that carries the loading reason is re-checked when a resolution meets it, and a real answer is written back only if the catalog item is still the same read (same `read_seq`, document and verdict). A busy or failed re-check is never kept.

## Rejected alternatives
- Routing composite in the daemon — the daemon would name the native chat backends (ADR-0004, harness-word gate) (code).
- Routing in the agent crate — the agent crate would have to know plugins and the registry (ADR-0003 boundary) (code).
- Refusing third-party harnesses only at launch while still loading their modules (the first chunk-6 cut) — runs plugin code before consent, against ADR-0453's last invariant (review, two reviewers).
- Third-party harnesses selectable in terminal mode once `NotYetSupported` goes — a dropped folder would run with no trust act (ADR-0453).
- A new `PluginState` variant for "not trusted" now — changes the wire and list mapping before T-165 designs the "off by user" state; weak, open as a user question (see Consequences).
- The ancestor walk-up for the plugins folder in every build mode — a release unpacked under a git folder never reads its own plugin and may adopt an ancestor's copy as the built-in (review).
- Taking usage probes from the harness when the usage book is built — the book is built before modules load (code).

## Rationale
Deep review with three reviewers over six fix rounds; the trust-axis reviewer traced every door (bus spawn/duplicate/new, restore, asset library, usage, `harness.list`) to `DaemonHarnesses::get`. Measured built-in load: release cold 3.43 s / warm 36 ms, debug cold ~44 s / warm 247 ms; fuel well under `FUEL_PER_CALL` (claude folder-load-set ~18%). Live lanes PASS through the plugin with the `cmd.exe /d /v:off /s /c "…"` console line for both CLIs.

## Consequences / invariants
- The daemon's only production scan passes `Trust::BuiltinOnly`; `Trust::All` is for tests. Reaching `HarnessRegistry::agent_harness` / `get` for a non-built-in id from production code breaks ADR-0453.
- Open (user questions, recorded in `docs/tracking.md`): a distinct "off by user" state vs reusing trap-disabled; the 3.43 s release cold load vs the 2 s `LOADING_WAIT`; guest calls under the library write lock when creating or moving settings files; a "still loading" verdict lingering in catalog-only views in narrow races.
- Chunk 7 narrows the native code to the named mechanisms and `chat.legacy`; `legacy_chat` needs its own harness-word-gate entry then.

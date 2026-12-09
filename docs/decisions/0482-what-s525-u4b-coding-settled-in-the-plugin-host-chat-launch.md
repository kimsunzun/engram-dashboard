# ADR-0482: What S52.5 U4b coding settled in the plugin-host chat launch and the daemon ports

- Status: Accepted (2026-12-09, basis: S52.5 unit U4b code review — deep, Claude lead + Claude risk-axis (secret boundary) + Codex, 4 fix rounds, all PASS; QA full regression, the claude, codex and real-host runtime lanes and a GUI run PASS — one mutation in the chat env filter survived, recorded below)
- Related: ADR-0475 (decisions 3, 4, 7, 15, 21) · ADR-0481 · ADR-0209 · ADR-0453

## Context
U4b made a manifest-only ACP harness run end to end in the daemon: the WIT additions, `PluginHarness` chat, the plugin host's `LinkGuest`, the daemon's `McpAttachWatch` and `AdapterRuntime`. The coder brief first said to keep the link's own secret screen only; that line was withdrawn because ADR-0475 decision 3 requires the daemon-wide live-bearer screen on every live guest input. Review then hardened every path a live bearer could take.

## Decision
1. **Every live guest input passes the daemon-wide live-bearer screen** (`DaemonBearers`: every agent's control token and the daemon's client token): the launch request, the permission request (tool call and options), the usage `_meta` and the forwarded profile env. A hit is `Unavailable`, which the link settles fail-closed.
2. **The bearer reaches the adapter only through the host's channels** (ADR-0475 decision 4): the token placeholder is refused anywhere in a chat launch (program, args, env values); the final program and args are checked against the live bearers before and after resolution; every chat env key and value is checked, except the host's own `ENGRAM_TOKEN` entry with the issued token. Refusals never carry a token, and name no key when the key itself holds one.
3. **Chat writes no token file**; both mail axes follow the launch (`mcp_chat` for chat). `RoutedHarness` routes the axes by mode, so built-in chat keeps the native file axis until U5.
4. **The manifest-default chat launch** carries the instructions text, folders and `artifacts.env` (applied after the profile env, its `ENGRAM_*` names dropped, overlaid before the CLI is resolved); it refuses launch materials it cannot carry, naming the WIT field.
5. **CLI identity for the sweep:** a script CLI is identified by Node and its script; a native CLI with no command-line identity is exempt only by launch role (a direct child of the adapter root, or the child of the `cmd.exe` wrapper naming it), never by image alone.
6. **Attach evidence** (`ControlRegistry` as `McpAttachWatch`): the `X-Engram-Attach` value is recorded with a binding only after `bind_session_if_absent` succeeds; values over 128 bytes count as none; `bound()` answers under a read lock and logs a missing-header warn once, after the lock is released.
7. **`DaemonRuntime`** fans the store's one listener out to the connections and the port's subscribers through a `Weak` (no ownership cycle; the store's drop-cancel still runs); prefetch queues boot GC, records its demand set, then ensures, so a retry asks for the same set after GC. `RuntimeStore::ended_unplanned` backs `AdapterRuntime::dead`.
8. **`chat_precheck` resolves the CLI from the launch's working folder**; `capabilities().session.resume` is true for an ACP chat launch; a third-party manifest with a chat table goes over ACP (`legacy` is honoured only for built-ins).

## Rejected alternatives
- One screen (the link's own issued bearer) for live guest inputs — another agent's live bearer in a permission payload, or this launch's own token with no MCP entry, reached the guest (review, against ADR-0475 decision 3). [review]
- Substituting the token placeholder inside chat env values — a guest writing it into `CODEX_CONFIG` would put the bearer on codex's command line (review). [review]
- Refusing `artifacts.env` in the default chat launch — TRD §9.4 assigns it to the host's child environment (review). [review]
- The listener holding the port strongly — an ownership cycle kept the store from dropping (review). [review]

## Rationale
Each decision closed a review finding with a concrete payload or path. QA: full regression (7903 workspace tests), the claude, codex and real-host runtime lanes, and a GUI run where mail sent mid-turn was delivered 43 ms after the turn ended.

## Consequences / invariants
- A test is owed: the chat env filter's exemption (`ENGRAM_TOKEN` key AND the issued token) — a mutation turning AND into OR survived QA; add cases for a non-`ENGRAM_TOKEN` key holding the host's token and an `ENGRAM_TOKEN` key holding a foreign live bearer.
- `chat_precheck` runs before `materialize`, so a plugin whose only CLI source is a materials `PATH` and that sets `chat.cli_env` is refused at precheck.
- U5 switches the built-ins to ACP and gives the built-in codex CLI its `app-server` identity.

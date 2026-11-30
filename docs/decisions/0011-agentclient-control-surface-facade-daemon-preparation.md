# ADR-0011: agentClient control-surface facade (daemon preparation)

- Status: Accepted (frontend integration, S12 preparation)
- Related: CLAUDE.md §5·frontend file structure · `api/{agentClient,embeddedClient,clientFactory}.ts`

## Context
When daemonizing, if the frontend calls `invoke`/Channel directly, the transport path (in-process ↔ WebSocket) cannot be swapped. Also, §5 (LLM-first control) requires every action to have a single control surface that the LLM can reach.

## Decision
Components and stores depend **only on the `agentClient` interface** (no direct ptyApi calls). The current implementation is `embeddedClient` (in-process, encapsulating invoke/Channel). `clientFactory` creates the singleton and exposes it as `window.__ENGRAM_AGENT__` (the §5 control surface). The daemon-stage `DaemonClient` (WS) is added with the **same interface**.

## Rejected alternatives
- **Scattered direct ptyApi invoke calls** — a daemon switch would force a full rewrite of every call site. The facade cannot be swapped.

## Rationale
Replacing the facade in one place absorbs the in-process ↔ daemon switch (daemonization = facade swap, not a rewrite). Exposing it on window makes a human click and an LLM call share the same entry point.

## Consequences / invariants
- **No direct ptyApi calls from components or stores** — always go through agentClient.
- DaemonClient must implement agentClient, not create a new interface.

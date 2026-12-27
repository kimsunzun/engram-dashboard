# ADR-0559: The ACP handshake has 30 s, and the launch waits follow it

- Status: Accepted (2026-12-27, basis: user decision in conversation + a survey of other clients' limits)
- Related: Amends ADR-0475 (decision 6, the 12 s handshake budget) · Amends ADR-0360 (decision 2, the 85 s bound and 88 s wait) · ADR-0201 (the link reports its own outcome) · `crates/engram-dashboard-agent/src/acp/session.rs` · `crates/engram-dashboard-agent/src/types.rs` · Amends ADR-0369 (decision 2, the launch wait values)

## Context
In the two-PC test of 2026-12-26 the first start of a claude chat agent on an older PC (one hard disk, 8 GB RAM) failed with `initialize: no answer within 12 s`; the same agent started on the next try. The adapter answers `initialize` before it starts `claude`, so the 12 s went into starting node and loading the adapter, most likely from a cold disk — inferred from the numbers below, not proven. The limit was 12 s because it had to stay below the 15 s link backstop; no slow disk was considered (ADR-0475 decision 6).

## Decision
1. **`ACP_HANDSHAKE_BUDGET` is 30 s**, for every harness's chat mode, the attach wait included. [User: 「zed 말고 다른곳도 한 30초 되나? 그게 맞으면 늘리고.」]
2. **`LINK_RESOLUTION_BACKSTOP` is computed as that budget + 3 s** (33 s), the margin it had before, so that it can no longer fall behind the budget. [Claude]
3. **The launch waits follow by their sum** (ADR-0360, ADR-0369): reply bound 103 s, caller 106 s, relay seat 109 s, relay caller (the CLI) 112 s. [Follows from 1]
4. **The failure text says what to do**: the agent did not start within 30 s, start it again; the number comes from the constant. Sending it as a code is another topic (tracking T-228). [User]

## Rejected alternatives
- **Keep 12 s** — a start that would have worked is reported as a failure on a slow PC. Grounds: measured (the failure; 0.6 – 1.1 s on an SSD and up to 3 s on that PC's next start).
- **No limit** — an adapter that never answers would hold the launch reservation for good; Zed added a 30 s limit where it had none. Grounds: code (Zed PR 43663).
- **A longer limit for the first start only** — needs to know what is in the disk cache; a restart of the PC makes every start a first one. Grounds: weak (reasoning only).

## Rationale
- Same kind of limit elsewhere: Zed PR 43663 30 s · ExMCP ACP client `initialize_timeout` 30 s · gate4agent 0.2.29 `initialize` + `session/new` 30 s · Claude Code `MCP_TIMEOUT` 30 s (an MCP server, not an agent). Shorter: codex `startup_timeout_sec` 10 s (MCP servers). Read 2026-12-27.

## Consequences / invariants
- A silent adapter is reported after 30 s instead of 12 s; until then the agent's launch reservation and one blocking-pool thread are held (about 38 s with the teardown). A stop or a daemon shutdown still ends it at once.
- The CLI's 112 s stays below the 2 minutes Claude Code gives a Bash command by default; another raise of this chain passes it.
- The shell restates the reply bound as one literal, pinned by a test (ADR-0369 decision 3).
- Whether the cold disk was the cause shows on that PC: start an agent as the first thing after a restart.

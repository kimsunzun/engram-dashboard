# ADR-0451: Agents cannot stop the daemon; daemon.stop is removed from the bus as an exception to LLM-first control

- Status: Accepted (2026-12-04, basis: user decision)
- Related: Amends ADR-0442 (decision 9 daemon.stop on the bus) · ADR-0447 · ADR-0444 (tray daemon item) · ADR-0445 (Quit) · CLAUDE.md 「설계 원칙」 LLM-우선 제어 · TRD `docs/process/S53-tray-only-launch/trd.md` §10

## Context
ADR-0442 decision 9 moved `daemon.stop` onto the shell side of the bus (S53 U7, commit 87b09426), so an agent could stop the daemon through the CLI whenever the shell was linked. The U7 review found that with a connection band showing (the shell not linked), an agent can no longer stop the daemon at all. Asked about that, the user decided agents should not stop the daemon in any state: 「ㅇㅇ 에이전트가 데몬을 끄면 안될것같음.」, then 「에이전트는 데몬을 못끄는걸로 해야될듯. 예외사항으로 처리.」 Agents run inside the daemon, so a stop ends the caller and every other agent with it. Ending an agent process is already kept off the bus on purpose (the agent help test keeps "kill" out — `crates/engram-dashboard-daemon/src/control/help.rs`).

## Decision
1. **No agent can stop the daemon.** `daemon.stop` is removed from the shell bus table (declaration, stop port, handler, help, tests); the catalog generation is bumped. No other bus, CLI or MCP path stops the daemon.
2. **Stopping the daemon is a person's action:** the tray daemon item 「데몬 끄기」 (ADR-0444) and tray Quit (ADR-0445). The shell's stop machinery those paths use (`DaemonClient::stop_daemon_blocking`, the stop flight, the stop-end push) stays; the bus-only wrappers go with the verb (name corrected 2026-12-04 — the first text named `stop_daemon_with_reason`, which the tray and Quit never used).
3. **An exception to CLAUDE.md 「LLM-우선 제어」**, recorded here. The agent help says the person stops the daemon from the tray ("Stop daemon" / 「데몬 끄기」), so an agent asked to stop it tells the person to do that.
4. Unchanged from ADR-0442 decision 9: invoke `daemon_shutdown`, the in-page `daemon.stop`, `shutdownDaemon` and `connection.stopCmd` stay removed — the UI does not stop the daemon on its own.

## Rejected alternatives
- **Keep `daemon.stop` on the bus (ADR-0442 decision 9).** An agent would end itself and every other agent; it also cannot work while a band shows. Rejected directly by the user.
- **Restore an LLM stop path for band states** (the old in-page command). A second command surface for an action the user does not want agents to take. Rejected directly by the user.

## Rationale
- User decision (quoted above). Consistent with the existing policy that agent process kills are not on the bus.
- The person always has the tray item and Quit, which work with or without a UI (S53 U6).

## Consequences / invariants
- The shell bus table, the daemon catalog and `prompts/engram-help.md` carry no verb that stops the daemon; a test pins that `daemon.stop` is not declared (and the agent help does not offer a daemon stop).
- `DaemonStopOk` and the bus reply words go with the verb; `StopOutcome`/`StopReason` stay for the tray and Quit paths and their logs.
- A future LLM-facing feature that would stop or restart the daemon needs a new ADR that revisits this exception.

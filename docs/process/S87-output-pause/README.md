# S87 — a spewing agent is paused instead of the app link being closed

One terminal agent that writes faster than the app takes it filled the link's one outbound queue; the daemon closed the link, the app came back, the replay filled the queue again, and every agent's screen dropped with it (T-80). The daemon now stops reading that agent's terminal until its backlog has gone out.

- Canonical ADR: ADR-0562.
- Tracking: T-80.
- Research: `docs/research/terminal-output-backpressure-2026-12-27.md`.
- Page for the user: `spec-brief.html` (Korean).

## TRDs

- `trd.md` — reviewed 2026-12-28, not built

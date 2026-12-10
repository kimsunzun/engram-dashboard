# S34 — killing a PTY agent mid-burst wedges the daemon connection

Killing a terminal (PTY) agent while it is still printing a burst blocked the daemon's `ClosePseudoConsole` call forever inside the connection's command task — that connection stopped answering while the shell still showed "connected".

- Tracking: T-79.
- Related ADRs: ADR-0001 (its "master drop → reader EOF, no hang" premise needs the pump to keep draining) · ADR-0206 (lanes, unchanged).

## TRDs

- `trd.md` — revision 3, landed (predates the `Implemented` stamp). PRD: `prd.md`.

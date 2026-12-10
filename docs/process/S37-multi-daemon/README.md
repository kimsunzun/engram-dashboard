# S37 — multi-daemon: daemon↔daemon agent mail between the user's own PCs

Engram daemons on the user's own PCs (same LAN, or home ↔ office across NAT) link to each other over iroh (QUIC, node-key identity, hole punching with relay fallback) and carry agent-to-agent mail between them. No external account and no separate install. v1 is mail only; the app controlling a remote daemon (shell → N daemons) comes later on the same link.

- Canonical ADRs: ADR-0388 – ADR-0395 · ADR-0399. PC-link UI redo: ADR-0462 – ADR-0468, ADR-0474.
- Research: `../../research/multi-daemon-federation-direction-2026-11-11.md` · `../../research/multi-daemon-iroh-link-plan-2026-11-11.md`.
- Tracking: T-85 · T-86 (join the later shell → N daemons stage).

## Documents

- `prd.md` — draft 2, D1–D7 decided.
- `trd.md` — U0 – U4 Implemented; U5 (two-PC check) not started — home network.
- `prd-pc-link-ui.md` · `trd-pc-link-ui.md` — PC-link UI redo, the settings slot and how PCs find each other; PRD+TRD review passed 2026-12-07; U1 – U4 Implemented, U5 (agent tree grouping) waits for S25's screen stage.

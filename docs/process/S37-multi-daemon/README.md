# S37 — multi-daemon: daemon↔daemon agent mail between the user's own PCs

Engram daemons on the user's own PCs (same LAN, or home ↔ office across NAT) link to each other over iroh (QUIC, node-key identity, hole punching with relay fallback) and carry agent-to-agent mail between them. No external account and no separate install. v1 is mail only; the app controlling a remote daemon (shell → N daemons) comes later on the same link.

- Canonical ADRs: ADR-0388 – ADR-0395 (U0, written after the PRD+TRD review, before coding) — ADR-0388 iroh link · ADR-0389 node-key identity per OS account · ADR-0390 mail only and the backstop · ADR-0391 cross-PC addresses · ADR-0392 no external account, no separate install · ADR-0393 remote rows in the ledger · ADR-0394 humans approve trust changes · ADR-0395 the OS account as the local trust boundary. ADR-0399 (U2, T49): drives without file ACLs are refused. PC-link UI redo: ADR-0462 – ADR-0468, ADR-0474.
- Research: `../../research/multi-daemon-federation-direction-2026-11-11.md` · `../../research/multi-daemon-iroh-link-plan-2026-11-11.md`.
- Tracking: T-85 · T-86 (join the later shell → N daemons stage).

## Documents

- `code-structure.html` — the main modules and types of the network code and which file to open, to skim (Korean, 2026-12-31, read from the code).
- `structure.html` — how the PC link is built and behaves, figure by figure, for people (Korean, 2026-12-30, checked against the code).
- `network-ui.html` — every network screen of the app (Korean, 2026-12-30): captures of the app, and the app's own components with made-up data for the states with the link on.
- `settings-look-background.html` — mock of the settings page in Chrome's style and the app at three background levels (2026-12-27); #1f1f1f chosen (ui-rules R26, R27).
- `ui-all-chrome-style.html` — every settings page, dialog, menu and control in Chrome's style, the reference for ui-rules R26 – R30; 「제안」 = behaviour not decided. `approval-look.html` — the approval popup's alternatives.
- `dialog-look.html` — four dialog styles; Chrome's chosen (ui-rules R28).
- `prd.md` — draft 2, D1–D7 decided.
- `trd.md` — U0 – U4 Implemented; U5 (two-PC check) not started — home network.
- `prd-pc-link-ui.md` · `trd-pc-link-ui.md` — PC-link UI redo, the settings slot and how PCs find each other; PRD+TRD review passed 2026-12-07; U1 – U4 Implemented, U5 (agent tree grouping) waits for S25's screen stage.
- `trd-refusal-lines.md` — T-225 localized refusal lines on the PC-link surfaces (ADR-0519); Implemented.
- `prd-pc-link-followups.md` · `trd-pc-link-followups.md` — follow-ups from the batched questions of 2026-12-09 (batch Apply, knock rows only, English copy, Korean particle, races T-204 – T-207, U4 recommendations); draft 3, review round 1 answered.

# S36 — connection band (frontend)

Frontend for the two connection bands the shell already decides (S21 stage 3): band text, one 「다시 연결」 button on both bands, and the LLM commands `connection.status` / `connection.reconnect` / `daemon.stop`. The version band carries no stop button. Material: parked branch `v0.4.1/feat/connection-ui-parked` (`4d25dfa7`) — rebuilt on master, not rebased.

- PRD: `prd.md` · TRD: `trd.md`
- ADR: ADR-0350, ADR-0356 (this topic), ADR-0345, ADR-0287
- Tracking: T-84 (update system — out of scope)
- Timeline: `docs/process/step-log.md` → `## S36`

## How it was decided

The pages shown on the way, oldest first (Korean). They show what was thought at that time, not how the app is now.

- **What the app says when the daemon is gone or has another version** (2026-11-10) - [connection-band.html](connection-band.html)
  - Problem: when the background process (daemon) died in use or had another version, the app showed nothing and the user had to go to the tray menu.
  - Shown: today's notice against two bands with buttons: "not connected" with Reconnect, and "different version" with Stop daemon and a confirmation.
  - Changed on the way: the Stop button on the version band was dropped the same day: 「높고 낮은거 빼고 안내만해.」 · 「그냥 다시연결로해. 끄기 말고.」
  - Outcome: two bands, both with only a Reconnect button; built 2026-11-10. ADR-0356 (amends ADR-0350). The look of the bands was redone later in S72 (ADR-0542).

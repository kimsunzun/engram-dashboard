# S100 — the PC connection page: what the user found before the two-PC test

The user tried the PC connection page on 2026-12-30 and could not test on: after "Make a new ID key" every setting was refused with a wrong reason. This topic fixes what was found, so the two-PC test of S37 can start.

- Tracking: T-377 (what the switch governs looks usable while it is off) · T-378 (the settings window's first size and place) · T-379 ("Copied" never goes back) · T-380 (a new ID key locks the page) · T-381 (one cause shown as an error of each field) · T-370 and the PC-link part of T-228 (raw English under a field).
- Found by Claude on the same page, 2026-12-30: "No PCs found nearby" while nothing searches · the end of an ID shown twice in a row without a name · the address lookup text says the IP is registered, the server gets the ID and the relay address · the tree and the settings page word one state differently.
- Canonical ADRs: ADR-0585 (a new key signs the verified list again) · ADR-0389 · ADR-0463 · ADR-0519 · ADR-0548.
- Pages of the area: `../S37-multi-daemon/network-ui.html` · `../S37-multi-daemon/structure.html`.

## Pieces

1. Daemon: a new key signs the verified list again (T-380 (1), (2)) — done, reviewed (deep), QA passed (`test-result.html`).
2. PC connection page: one notice for a block of the whole page, controls that cannot be used are off, texts, the copy button (T-377, T-379, T-380 (3) – (5), T-381, T-370) — TRD reviewed, then changed by the user (`trd.md` "Changes after the review").
3. Shell: the settings window's first size and place (T-378) — TRD reviewed, mocks shown (`settings-mocks.html`).
4. From the two-PC test: T-383, T-384, T-382, T-301 — in the same section of `trd.md`.

`capture-harness/` renders the app's own components with made-up states (link on, blocked, off) for mocks and result pages.

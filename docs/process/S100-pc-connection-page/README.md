# S100 — the PC connection page: what the user found before the two-PC test

The user tried the PC connection page on 2026-12-30 and could not test on: after "Make a new ID key" every setting was refused with a wrong reason. This topic fixes what was found, so the two-PC test of S37 can start.

- Tracking: T-377 (what the switch governs looks usable while it is off) · T-378 (the settings window's first size and place) · T-379 ("Copied" never goes back) · T-380 (a new ID key locks the page) · T-381 (one cause shown as an error of each field) · T-370 and the PC-link part of T-228 (raw English under a field).
- Found by Claude on the same page, 2026-12-30: "No PCs found nearby" while nothing searches · the end of an ID shown twice in a row without a name · the address lookup text says the IP is registered, the server gets the ID and the relay address · the tree and the settings page word one state differently.
- Canonical ADRs: ADR-0585 (a new key signs the verified list again) · ADR-0389 · ADR-0463 · ADR-0519 · ADR-0548.
- Pages of the area: `../S37-multi-daemon/network-ui.html` · `../S37-multi-daemon/structure.html`.

## Pieces

All implemented, 2026-12-30. Result page = in the QA repository · design = `trd.md` (Implemented) · leftovers and the questions left to the user = T-390.

1. Daemon: a new key signs the verified list again (T-380 (1), (2); ADR-0585).
2. PC connection page and the daemon words behind it: one line for a block with the button that ends it, questions in a dialog only, refusals in the page's own words, grey while the switch is off, a page that keeps still, the copy button (T-377, T-379, T-380 (3) – (5), T-381, T-384, T-370; ADR-0586).
3. Shell: the settings window's size, place, remembered size and minimum (T-378; ADR-0587).
4. From the two-PC test: "Starting…" right of the name (T-383), the focus frame (T-382; ADR-0588), a removed PC under PCs nearby (T-301).
5. After the user's look at the result page and the two-PC run of 2026-12-31 (2027-01-01): the relay row says one thing once, no empty line under a list, no link claimed while the daemon is gone, the end of a link as "last connected", and the small finds of T-398 (ADR-0600; leftovers = T-403).
6. After the user's answers of 2027-01-01 (2027-01-02): settings rows as on other products' pages (ADR-0606), nothing grey for a lost daemon, one popup and two sentences for a failed command (ADR-0607), one function and one component for times (ADR-0608); leftovers = T-408. Pictures shown to the user = the `*.png` of this folder.

`capture-harness/` renders the app's own components with made-up states (link on, blocked, off) for mocks and result pages.

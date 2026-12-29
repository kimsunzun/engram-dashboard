# ADR-0586: A block of the whole PC connection page is said once, known refusals are worded by the page, and its question never leaves the page

- Status: Accepted (2026-12-30, basis: user 2026-12-30 「이것도 트레킹올려 뭘 테스트하라는거야」, 「현재 pc 밑으로는 다 회색? 느낌으로 되야되는거 아닌가?」, 「ㅇㅇ 쭉 진행해」; user 2026-12-25 「에러는 그냥 코드로 하는게 좋음」; S100 TRD review PASS 2026-12-30. Decisions 2, 3 and 6 are Claude's)
- Related: Amends ADR-0519 (decisions 1 and 3 on reasons and the shown cause) · Amends ADR-0549 (decision 5 on what Not this run does and where it sits) · Amends ADR-0463 (decision 2 as the page shows it) · Amends ADR-0548 (decision 2 for a refusal of the whole page) · ADR-0389, ADR-0585 (the trusted list) · ADR-0547 (the first-second hold) · ADR-0552 (phones share the endpoint) · `docs/process/S100-pc-connection-page/trd.md` part A · `docs/research/settings-window-and-blocked-page-2026-12-30.md` B, C, E

## Context
While the trusted list was changed outside Engram the daemon refuses every change. The page showed that one cause four times, as an error of each connection method, with red frames as if the typed values were wrong, in Korean and raw English in one line, and with nothing that ended it. The question that ends it was gone: "Not this run" had taken it out of the list until the daemon restarts. With the switch off, what the switch governs looked usable.

## Decision
1. **One cause for the whole page is said once, in a bar at the top**, with the button that ends it where a person can. What the daemon refuses then is off and grey with its values readable; no reason stands at the controls. While that bar stands, a refusal `blocked` is not drawn at its control; without it every refusal is drawn there.
2. **The question opens from the bar, in the approval popup's own dialog**, not as a card in "This PC". Opened by a person it has no first-second hold, takes a question that was put off, and can be closed without an answer.
3. **While the state needs a human, one system question is always listed.** "Later" (10 minutes) and "Not this run" only silence it, for its kind and not for one request; the row says which (`later` | `run`).
4. **Refusals carry typed reasons** (`blocked`, `bad_value` + field, `name_taken`, `already_listed`, `own_id`, `list_not_writable`, `link_busy`), and so does the endpoint's failure (`bad_server`, `port_in_use`). For these the page has its own sentence and shows no English detail, but for `list_not_writable`. Any other keeps head, action and detail.
5. **With "Connect with other PCs" off, Other PCs, PCs nearby and the connection methods are off and grey**, with one line per group; the methods not while phones may connect. Copy ID and Remove stay. A method whose typed value has not landed stays usable, since the switch will not go on before it is corrected.
6. **An agent's request cannot be allowed while the page is blocked**, but for a new key; it can be denied.
7. The daemon keeps accepting a method's values while the switch is off: only the page changed.

## Rejected alternatives
- **An icon and the reason at every blocked control** (Chrome's managed settings) — the reason is the same everywhere, and nothing at a control can end it. weak, shown to the user as an alternative.
- **Hide the lists while the switch is off** (GNOME Bluetooth) — a listed PC could not be removed then. Grounds: code.
- **Grey without a word** (PowerToys) — the methods stand about 780 px below the switch, so the cause is out of sight. Grounds: measured (`link-off.png`).
- **`blocked` on every refusal of the store** — a save refused while the state is ready would vanish: no bar, and nothing at the control. Grounds: code (review).
- **Grey every method while off, without exception** — a refused server address could not be corrected, and the switch waits for it. Grounds: code (review, both families).

## Rationale
- PowerToys' Power Display page after a crash: one bar with the button above everything, the page below off. GNOME's banner example: "Unlock to change settings". Microsoft: disable subordinate controls and say why.
- Material and Syncthing: the error takes the place of the help line and says what is accepted.

## Consequences / invariants
- A new state word needs its line in `pageBlock`; an unknown one is a block without a button.
- A new reason goes into the vocabulary on `refused()`, the page's union and `prompts/engram-help.md` together.
- Nothing may take a system question out of the list while its state lasts.
- The grey of a group ends at a dialog opened from it (`Modal` resets the context).

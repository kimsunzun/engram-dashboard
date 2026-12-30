# ADR-0593: A listed PC can be edited while the PC link is off

- Status: Accepted (2026-12-31, basis: user 2026-12-30 on the S100 result page, asked whether Edit… should stay off: 「어쨋든 관행 따라해봐 이건」; built in 59038ff3e)
- Related: Amends ADR-0586 (decision 5 on what stays usable in the menu of a listed PC) · `docs/conventions/ui-rules.md` R55 · `docs/research/remembered-entry-while-feature-off-2026-12-30.md`

## Context
With "Connect with other PCs" off, ADR-0586 left Copy ID and Remove usable in the menu of a listed PC and greyed Edit…. The user saw it on the result page and asked for what other products do.

## Decision
While the switch is off, Edit…, Copy ID and Remove of a listed PC all work. The rest of ADR-0586 decision 5 stands.

## Rejected alternatives
- **Edit… greyed, Remove working** (as first built) — code: none of the products read does this for a switch of the whole feature.
- **Edit… and Remove both out of reach** (GNOME's Wi-Fi page, Android's Bluetooth details) — code: those products take the whole list or page away when the feature is off; here the list stays (ADR-0586 decision 5).

## Rationale
- Name and address are stored data; changing them needs no connection.
- The products that keep the list keep both: Android's saved networks, ChromeOS's known networks, KDE's connections, nm-connection-editor (sources in the research report).

## Consequences / invariants
- The menu of a listed PC takes no part in the grey state of its group (`src/slots/settings/pcLink/otherPcs.tsx`; test `switchOff.test.tsx`).
- While the page is blocked (ADR-0586 decision 1) Edit… is off as before: the daemon refuses the change.

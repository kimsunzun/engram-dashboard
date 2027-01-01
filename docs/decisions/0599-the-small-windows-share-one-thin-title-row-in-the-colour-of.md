# ADR-0599: The small windows share one thin title row in the colour of the tab row

- Status: Accepted (2027-01-01, basis: user decisions of 2027-01-01 for one shared row, a thinner one and the coloured band, quoted below; the exact values are main (Claude) decisions; not yet built when this was written) · partly replaced by ADR-0610 (decision 3, the icon)
- Related: Amends ADR-0594 (decision 2, an icon before the title, and the consequence that the row keeps the usual height) · Amends ADR-0591 (decision 2, the look of the title row) · ADR-0546 (one look for the whole app) · `docs/conventions/ui-rules.md` R27 · R30 · `docs/process/S102-light-windows/trd.md` D18 · `docs/process/S102-light-windows/title-row-look.html` · `docs/research/small-window-title-bar-look-2027-01-01.md` · Amended by ADR-0610 (decision 3, the icon)

## Context
The presets window, the launch-blocked window and the reference graph while it is alone were built with a grey band that held only text, and their heights and text positions differed. The user found them plain and thick: 「뭔가 좀 이뻐야 되지 않을까? 기능은 그대로 가져가고」, 「뭔가 뚱뚱해서 맘에 안들었는데」.

## Decision
1. **One shared part draws the title row of all three windows** (user 「어쨋든 공용룰로 하면 될것같아」). It takes an icon, a title and the close action; no kind draws its own.
2. **The row is 32 px high and keeps a coloured band**: the background and edge of the tab row, clearly parted from the content (user 「위에 바에 색칠? 되어있고 확실히 구분되는게 난 괜찮다고 생각되는데」). No other line.
3. **In it stand a one-colour icon, the title (13 px, weight 500) and a round, quiet ×**, in the text colours of the tab row. All three dim when the window is not focused.
4. **The look follows ui-rules R30 (Chrome) except the height.** The band is Chrome's tab strip; the icon, title and × are its side panel header.
5. **The graph's title, which is its tab, gets a hover fill** as the sign that it can be dragged (ours, no outside source).

Behaviour does not change: drag, double press, ×, Esc, menus, minimum sizes.

## Rejected alternatives
- **The content's background without a band**, with a thin line under the row — the user wants the bar coloured and clearly parted (quote in decision 2). Grounds: weak, rejected directly by the user.
- **A 40 px row**, as high as the tab row and Chrome's side panel header — 「뭔가 뚱뚱해서 맘에 안들었는데」, said of the built row. Grounds: weak, rejected directly by the user.
- **A coloured icon per kind** (the Windows 11 mock) — R30 settles on Chrome. Grounds: weak (rule R30, a user decision).
- **A band darker than the content** (the VS Code mock) — same rule; it would also be a second bar colour beside the tab row's. Grounds: weak (rule R30, a user decision).

## Rationale
- A band is Chrome's own way at the top of a window; its side panel header has none because it is a panel inside a window.
- 32 px is the height of the WinUI title bar and of VS Code's modal editor header (research report).
- With the tab row's colour the graph window keeps its bar colour when a second tab comes.

## Consequences / invariants
- ★A new small window uses the shared part★: no title row, height or colour of its own.
- ★The band takes the tab row's colour tokens★, so every theme follows; in e-ink the edge is black.
- A second tab or a split in the graph window brings the usual 40 px row, so the content moves by 8 px, and back when the graph is alone again. ADR-0594 had kept the height to avoid that; accepted for the thinner row.
- In behaviour the graph's row stays a mode of the usual title row (ADR-0594); only its look comes from the shared part.
- The settings window keeps its row.

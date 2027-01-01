# ADR-0610: A light window has no icon before its title, the graph window keeps its own

- Status: Accepted (2027-01-01, basis: user decision of 2027-01-01 on a recommendation of main (Claude), quoted below; not yet built when this was written)
- Related: Amends ADR-0599 (decision 3, the icon) · ADR-0591 (light windows) · ADR-0594 (the graph window docks) · `docs/conventions/ui-rules.md` R60 · `docs/research/small-window-title-icon-2027-01-01.md`

## Context
ADR-0599 put an icon before the title of all three small windows, after Chrome's side panel header. The user had not seen that elsewhere: 「아이콘이 있는걸 딱히 본적은 없어서. 있어도 되긴하는데 구지 안맞으면 역효과라서」, 「아이콘이 있으면 더 좋긴하지만 무조건 넣기엔 애매하네」. The research showed that the model was read wrong: Chrome shows that icon only for panels of extensions, not for its own.

## Decision
1. **The title row of a light window (presets, launch blocked) has no icon**; the title stands where the icon stood.
2. **The reference graph's title keeps its icon**: it is a tab that docks.
3. The user agreed to the recommendation as a whole: 「다른건 그대로 하면되는데」.

## Rejected alternatives
- **Keep the icon in all three** (JetBrains' own dialog title row, WinUI's control allows it) — these windows are looked at for a moment, and the title says what they are; the symbol of a preset is not a known one. Grounds: weak (guideline and products), rejected directly by the user.
- **Remove it in all three** — VS Code, Unity and Unreal put an icon on a tab. Grounds: weak (products), rejected directly by the user.

## Rationale
- Microsoft's Win32 guide: "Dialog boxes don't have title bar icons. Title bar icons are used as a visual distinction between primary windows and secondary windows."
- Unity's Select Preset window has none, and its tabs have one.

## Consequences / invariants
- ★A new light window gives no icon★; a main feature in a window that docks does.
- The shared title row no longer takes an icon; the graph's row draws its own from the shared icon part.
- The rest of ADR-0599 stands.

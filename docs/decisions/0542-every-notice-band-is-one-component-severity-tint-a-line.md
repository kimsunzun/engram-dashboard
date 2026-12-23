# ADR-0542: Every notice band is one component: severity tint, a line above and below, an icon, the action after the text

- Status: Accepted (2026-12-24, basis: user 2026-12-24 (「이부분 뭔가 어색하다 띠와 탭 경계가 뭔가 없어서 그런가」 · 「리커넥트 버튼도 색상인가? 어잿든 뭔가 싼티나고」); the look itself is main's default from the research, decision pending until the user has seen it)
- Related: ADR-0287 · ADR-0306 (the notice layer) · ADR-0350 · ADR-0356 (connection band) · `docs/process/S72-tray-test-followups/trd.md` D1–D4 · Amends ADR-0277 (the gap between stacked bands)

## Context
In the dark theme the band's surface was 1.03:1 against the tab bar and its bottom line was the bar's own colour, so nothing separated it from the tabs. Four bands carried copies of the same classes.

## Decision
One component draws every band of the notice layer: a severity tint over an opaque surface, a 1px line in the severity colour above and below, a severity icon instead of the left bar, the action as a bordered button right after the text, ✕ at the far right. The surfaces and lines are theme tokens; e-ink uses its plain surface and border, where the icon's shape carries the severity.

## Rejected alternatives
- Keep the left bar and only add a line — none of the surveyed apps marks a band by a left bar. Grounds: research (weak).
- The action at the far edge next to ✕ (Fluent, Primer) — equally common; next to the text it reads as part of the message. Grounds: narrative (weak).
- A strong fill as VS Code's banner — too loud for a band that can stay up for long. Grounds: narrative (weak).

## Rationale
- WinUI InfoBar, Fluent MessageBar, Primer Banner and Firefox separate a band by tint and line; Chrome by a line. Research: `docs/research/tray-followups-band-title-row-tray-clicks-2026-12-24.md` Part A.

## Consequences / invariants
- A new band uses the component; it adds no classes or colours of its own.
- The band's surface stays opaque: it lies over the canvas, and the notice layer has no background of its own any more — the bands' lines separate them, the first band alone drawing one above.

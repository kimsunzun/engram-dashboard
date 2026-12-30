# ADR-0588: The focused slot has a neutral 1 px frame, drawn only while two or more content slots are visible

- Status: Accepted (2026-12-30, basis: user 2026-12-30 「저 사각박스 파란색인거 맘에 안드네」, 「선택된거 맞아」; the colour and the rule for one slot are Claude's from the survey; the user saw both frames on the S100 result page, asked how others do it, and chose the grey on 2026-12-31: 「회색으로하고」)
- Related: Amends ADR-0168 (decision 1 focus ring) · ADR-0066 (decision 4, the frame's first strength) · `docs/research/still-pages-and-active-pane-2026-12-30.md` 2 · `docs/tracking.md` T-382

## Context
The focused slot had a 1 px frame in the accent colour at 40 %. The user dislikes the blue, and saw it on the settings window and on an empty main window, where one slot fills the tab and there is nothing to tell apart. On the dark background it reached 2.05:1.

## Decision
1. **The frame is 1 px `--grey-field-line` at full strength** (dark `#737373`, 3.48:1 on `#1f1f1f`). e-ink keeps its black line.
2. **It is drawn only while two or more content slots are visible in the tab.** A tree beside one agent counts as one. Only a content slot gets it: a focused control slot (tree, settings, usage) has none.

## Rejected alternatives
- **Dim the other slots** (Ghostty, WezTerm, VS Code's setting) — agents that are only watched get harder to read. Grounds: measured (muted text 4.59:1).
- **2 px accent line along the top edge** (VS Code's active tab) — the strongest cue, but blue; rejected directly by the user's dislike of the blue.
- **A weaker blue** — ADR-0066 cites user complaints about weak marks in VS Code and JetBrains. weak.

## Rationale
- Blender marks its active area with a neutral line; Blender, kitty and Windows Terminal draw none for a single pane.
- WCAG 1.4.11 asks 3:1 of a part needed to recognise a state; the old frame did not reach it.

## Consequences / invariants
- With one content slot nothing shows whether the keyboard is in the tree or in the slot; the old frame did not tell either, since it stays on the last content slot (`ui-rules.md` R45).
- A quieter colour must not become a weaker one: keep 3:1 in every theme.

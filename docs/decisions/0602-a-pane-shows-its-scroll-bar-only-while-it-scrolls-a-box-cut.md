# ADR-0602: A pane shows its scroll bar only while it scrolls, a box cut to a height keeps it in view

- Status: Accepted (2027-01-01, basis: user decisions quoted below and a survey of other products; which surface is which is Claude's)
- Related: Amends ADR-0053 (Scope expansion: which surfaces show the bar only while scrolling) · ADR-0592 (the page does not move) · ui-rules R61 · `docs/research/scroll-bar-visibility-2027-01-01.md` · tracking T-147

## Context
ADR-0053 says that every scroll surface goes through one part, whose bar shows only while scrolling. 37 places never did: they had the bar of the system, 15 px wide, in the system's grey, always there. The user: 「잠깐 나오다 사라지는건 공용룰로 하면 좋을듯」, and 「스크롤이 계속 보여야되는거하고 아닌걸 구분하는것도 중요한데 어쨋든 정리가 필요할듯.」

## Decision
1. **What fills a pane shows its bar only while it scrolls**, gone 0.5 s after: the chat, the text of a file, the agent tree, the library's tree, table and right side, the fields of a preset.
2. **What is cut to a height inside something else keeps its bar in view as long as there is more**: menus and drop-downs, dialogs, the settings, lists and notices with a largest height, text fields, a wide code block or table in a text. There the bar is what says that there is more.
3. **One look**: every bar of the system is thin and has the theme's colour (`--scrollbar-thumb`), as the shared part has.
4. **The system's own bars stay where they are**, styled by one rule for the whole app; no surface is rebuilt on the shared part for this. They go on taking their room, so a pane keeps an empty strip at its right edge while its bar is hidden, and nothing moves when it shows (ADR-0592). Staying in view is the default; a pane says that its bar hides.
5. The terminal keeps its bar as it is (it also shows under the pointer), and so do the notice stacks built on the shared part, and the phone.

## Rejected alternatives
- **Hidden until scrolled, everywhere** — in menus and small boxes people then miss choices. Grounds: survey (VS Code keeps the bar in menus and drop-downs always visible; Baymard's tests; Nielsen Norman on drop-downs).
- **Also shown while the pointer is over the pane, as in VS Code** — already rejected directly by the user for the chat and the terminal (ADR-0053, 2026-08-21).
- **Every surface on the shared part** (ADR-0053's own aim) — its viewport breaks what sizes itself by its scroller: the virtual trees and the table, popups, dialogs. Grounds: code (`FloatingLayer.tsx`, `Modal.tsx`, `ListTable.tsx`).
- **The Windows overlay bars of WebView2** (`ScrollBarStyle::FluentOverlay`), without a strip — one switch for the whole app, so menus could not keep theirs; not measured. weak

## Rationale
- Products that hide the bar in a pane: VS Code, GitHub Desktop's lists, macOS, Windows' own controls. None hides it in a menu.
- Settings and dialogs split between products, so they keep a visible bar as before.

## Consequences / invariants
- A new pane that scrolls must say that its bar hides, or it stays in view.
- Code that tells a press on the bar by its width (`onScrollbar`) relies on decision 4.

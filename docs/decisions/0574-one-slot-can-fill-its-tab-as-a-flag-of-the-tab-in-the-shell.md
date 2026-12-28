# ADR-0574: One slot can fill its tab, as a flag of the tab in the shell; showing anything else in the tab ends it

- Status: Accepted (2026-12-29, basis: TRD trd-view-keys.md, passed in review; decision pending: offered to the user with a recommendation, who said to go on without naming it)
- Related: ADR-0568 (the key and its bar) · ADR-0035 (the shell owns the layout) · ADR-0066 (the focused slot) · ADR-0564 (one resize step) · ADR-0569 (where the focus goes) · `docs/process/S90-shell-refactor/trd-view-keys.md` B · Amends ADR-0536 (decision 3, Ctrl+Shift+Enter in the chat box)

## Context
With several slots in a tab there was no way to read one of them large and come back. Orca and herdr, the two apps of the same kind the user named, both have it beside full screen. What must be settled is where the state lives and what ends it, because many writes change a tab and content must not land where nobody sees it.

## Decision
1. **The state is one flag of the tab in the shell, "the focused slot fills the tab"**, not a second slot id. The real layout (`slot_rects`, spatial words, split ratios) is untouched; the page draws the filled slot over the canvas and hides the others and the dividers.
2. Only a content slot (an agent or an empty slot) can fill. Expanding another slot focuses it in the same write.
3. **It ends when anything else in the tab is shown or changed by a write**: a split, the close of any slot, the focus on another slot, content put into another slot by a person or an agent, F6 to another slot, the settings shown there; and when the filled slot gets a control slot's content. The table per write is TRD decision 10, one test per row.
4. It stays over a tab switch, a move of the tab and a restart. A tab cannot be docked onto a filled tab's canvas.
5. Hidden terminals keep their size until they show again.
6. Ctrl+Shift+Enter toggles it, once per press. While it is on, the tab has a button that ends it, and the slot menu says "Collapse slot".

## Rejected alternatives
- **The id of the filled slot beside the focused slot** — the two could differ: a click into the filled slot would move the focus and end the fill. Grounds: review, code.
- **The fill follows the focus to the next slot** (Windows Terminal, iTerm2, herdr) — VS Code, Orca, Zed, tmux and WezTerm end it, and VS Code decides where products differ (ADR-0568). Grounds: code.
- **Content an agent puts into a hidden slot leaves the fill on** (herdr-app for a pane without the focus) — a person who opened something would see nothing happen; five terminals end it for any pane a script opens. Grounds: code.
- **Page-only state** — an LLM could not read or set it, and the shell's writes that end it would have to be mirrored. Grounds: code (ADR-0035).

## Rationale
- Ten products read in source: `docs/research/pane-fill-fullscreen-zoom-2026-12-29.md` 1 to 3. The key is Orca's and iTerm2's (Cmd there).

## Consequences / invariants
- `layout/manager.rs` has no common write path that knows the tab: a new write to a tab's slots or focus must say whether it ends the fill, and adds a row to the table test.
- What shows a slot without a write (F6 to a control slot, `show_settings`, the leave prompt) calls collapse itself.
- The reference graph gives up Ctrl+Shift+Enter; its other keys for the same action stay.

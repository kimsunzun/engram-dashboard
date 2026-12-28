# ADR-0571: F6 moves the keyboard focus through every slot of the tab, and the focus ring stays on the last content slot

- Status: Accepted (2026-12-29, basis: TRD trd-view-keys.md, passed in review; the user asked for all agreed keys by convention, quoted in ADR-0568)
- Related: ADR-0568 (the key and its bar) · ADR-0569 (where the focus goes when it is lost) · ADR-0073 and ADR-0224 decision 3 (control slots and the focused slot) · ADR-0526 (decision 2, the area comes from the DOM focus) · `docs/process/S90-shell-refactor/trd-view-keys.md` A

## Context
There was no key to go from one slot to another. The shell's focused slot (the ring) is set only for content slots (an agent or an empty slot), and the keymap reads its area from the DOM focus. A key that goes through every slot has to say what the ring does while the keys are in the agent tree, settings or a library.

## Decision
1. F6 and Shift+F6 go to the next and previous slot of the shown tab in the shell's screen order, wrapping, control slots included, from a terminal and a text input too.
2. The key moves the DOM focus. The shell's focused slot moves with it only for a content slot, as with a click.
3. **The ring says which slot "Open" and the slot commands act on, not where the keys go.** While the keys are in a control slot it stays on the last content slot, and the control slot marks its own row or control.
4. On arrival the focus goes to what had it last in that slot, else to its input (terminal, chat box, tree, first control in settings and usage), else to the slot's root.

## Rejected alternatives
- **The ring follows F6 onto control slots** — "Open" in the agent tree would then go to the first empty slot instead of the slot the person worked in, and a click does not do it either. Grounds: code (`selectOpenTarget`, `LayoutLeaf`).
- **Skip the agent tree and settings** — VS Code and Zed take the side bar into the cycle. Grounds: code.
- **Leave F6 to the program in a terminal** (Windows Terminal, GNOME Terminal, Konsole) — a person who came into a terminal with F6 could not leave it with F6. VS Code keeps the key (`DEFAULT_COMMANDS_TO_SKIP_SHELL`). Grounds: code.

## Rationale
- F6 between splits: Visual Studio "Next split pane: F6"; Chrome's split view. A fixed order that wraps: VS Code, Zed.
- VS Code keeps the full mark of the last active editor while its side bar has the focus and marks the row there.
- Sources: `docs/research/shortcut-precedents-2026-12-28.md`, `focus-zoom-fullscreen-2026-12-28.md` B, `pane-fill-fullscreen-zoom-2026-12-29.md` 4.

## Consequences / invariants
- Every slot has a root of its own that can take the focus (`data-slot-root`), so F6 stops at a new kind of slot too; one with an input names it in `slotInput`.
- Not checked when this was written: whether WebView2 passes F6 to the page with a real keyboard.

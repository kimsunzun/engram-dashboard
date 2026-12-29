# ADR-0569: The keyboard focus goes back into the shown tab when a tab change, a closed slot or a press beside a terminal took it

- Status: Accepted (2026-12-29, basis: review of the S90 item 8 change and the products named below; no user decision) · partly replaced by ADR-0577 (consequence, the picker's case left open)
- Related: ADR-0526 (decision 2, the area comes from the DOM focus) · ADR-0066 (the focused slot and its ring) · ADR-0568 (the keys) · ADR-0566 and ui-rules R44 (popups and dialogs give the focus back first) · ADR-0531 (decision 5, still open) · `docs/research/focus-zoom-fullscreen-2026-12-28.md` section A · Amended by ADR-0577 (consequence, the picker's case left open)

## Context
The keymap reads its area from the DOM focus. When a tab changes, a slot closes or a person presses a place that takes no focus, the browser leaves the focus on the page body: the focus ring still shows a terminal, but its rows do not apply. With Ctrl+W as a default key (ADR-0568) that turned the shell's "erase a word" into closing the whole tab. No user decision was taken on the rule itself; it follows the bar the user set for ADR-0568, a widely known product that does the same.

## Decision
1. **After the shown tab changed or a slot left it, a lost focus goes to the element that had it last in that tab, else into the content of the tab's focused slot** (a terminal's own input, else the slot's root). The same for the first tab a window shows, and whoever made the change: a key, a click or an agent's command.
2. **Only a lost focus is moved**: never away from an element that has it, except a button in the title row or a notice that the mouse left it on, and [Start] on the panel of a failed start, which goes when the agent runs. A dialog or popup comes first and gives its own focus back. No window is raised.
3. **A press beside a terminal keeps the terminal's focus**: the split divider takes none, and the terminal's margin gives it to the terminal.
4. **With a finger as the main pointer no terminal or text field gets the focus**: it would open the on-screen keyboard.
5. A press on another slot that takes no focus (the agent tree's empty part, usage, settings) stays as it is: the person left the terminal, and Ctrl+W is the app's key there.

## Rejected alternatives
- **Take the keymap area from the shell's focused slot when the focus is on the body** — ADR-0526 decision 2 rejects it: the focused slot does not say whether the focus is in its terminal, its chat box or a popup. Grounds: code.
- **One rule for every click in the canvas** — the ring follows a click only after the shell has answered, so the slot left behind would get the focus. Grounds: code.
- **Leave the first tab of a window without focus** — Windows Terminal focuses its active control at startup, and a new pop-out would show the ring on a terminal that gets no keys. Grounds: code.

## Rationale
- Windows Terminal `Tab.cpp` ("transfer focus to the last focused terminal control in our tree of controls"), VS Code `editorGroupView.ts`, Zed `pane.rs` and Chrome `browser_view.cc` (`StoreFocus` / `RestoreFocus`) all give a tab back the focus it had.
- VS Code keeps the focus where it was on a touch tap of a tab (`multiEditorTabsControl.ts`).

## Consequences / invariants
- Places: `ShownTabFocus` (tabs, slots, title row, notices), `terminalFocus.ts`, `LayoutLeaf` (the terminal's margin), `Splitter`.
- A new thing drawn beside or over a terminal that takes no focus must not leave it on the body.
- The ring stays on the last content slot while the focus is in a control slot (ADR-0571). Open: an agent put into the shown empty slot (ADR-0531 decision 5 leaves the picker's case to the user) and a switch to the terminal view give no focus.

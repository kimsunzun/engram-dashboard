# ADR-0538: The library screen's and the preset editor's keys are default keymap rows in two new areas, libraryScreen and presetEditor

- Status: Accepted (2026-12-23, basis: main's decision while merging master (S25, S52) into S68; the two area names are pending the user)
- Related: Amends ADR-0526 (decision 1, two more area values) · ADR-0505 (one keymap) · ADR-0533 (menus register as open popups) · ADR-0535 (a shown key would act on that place) · ADR-0493 (the shared `ContextMenu`) · `docs/tracking.md` T-285

## Context
S25 added nine shortcuts to the single key table of `src/commands/keybindings.ts` (library: back, forward, refresh, find; preset editor: close card, undo, redo, save) with its own context gates. S68 replaced that table and its listener with the keymap, so the merge could not keep S25's table: its rows had to become default keymap rows or stop working. ADR-0526 lists the area values, and none of them means "inside a library slot" or "inside a preset editor".

## Decision
1. **Two more area values: `libraryScreen` and `presetEditor`.** They are the prefixes of the commands their rows run (`libraryScreen.back`, `presetEditor.save`), by ADR-0526's rule that areas use the app's existing words. Markers: `data-library-slot` and `data-focus-scope="preset-editor"`. The names are pending the user (T-285); renaming one is one value in `src/keymap/areas.ts`.
2. **The rows are declared beside their commands** (`src/slots/library/list/listCommands.ts`, `src/components/preset/presetEditorCommands.ts`), one set per platform (`src/keymap/platform.ts`).
3. **S25's "not while typing" rule stays, as each command's `when`.** Refresh and Find also act in a text field; back, forward and every editor key do not.
4. **The commands register at boot** (`src/commands/contributions.ts`), because a user row is judged against the registry before any library or editor is on screen.
5. **S25's other key handlers stay in their components** — list and tree arrows, popovers, forms. Moving them is a topic of its own (ADR-0505).

## Rejected alternatives
- **Keep S25's table and listener beside the keymap** — two listeners would answer the same key, and an LLM could neither list nor rebind these keys (ADR-0505). Grounds: code.
- **Put the rows in `slot` or `global` and gate them by `when` alone** — `keybindings.list` would then show Ctrl+Z or F5 as working everywhere, and a user row in the same area would replace a key of a screen it does not mean. Grounds: code.

## Rationale
- S25's own gates were "focus is inside a library slot" and "focus is inside a preset editor", which is what an area is (ADR-0526 decision 2).

## Consequences / invariants
- The slot menu's popup registration and focus return (ADR-0533; `useMenuFocus`) now live in `src/components/ui/ContextMenu.tsx`, so every menu built on it has them. ADR-0533 still names `SlotContextMenu.tsx`.
- A user row on a key that one of S25's own handlers uses, in an area around it, takes the key first: the keymap listens in the window's capture phase.
- An element inside a preset editor that closes itself on Esc carries `data-own-escape`; without it, Esc closes the detail card instead.

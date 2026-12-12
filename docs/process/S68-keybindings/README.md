# S68 — keyboard shortcut system

User-rebindable keyboard shortcuts on top of the command registry: a default keymap table (key + command + area), a user keymap stored apart from settings, focus-area resolution in each window, and LLM commands to list, set and reset bindings. Replaces the single-entry `BINDINGS` table in `src/commands/keybindings.ts` (tracking T-42).

## Status

- 2026-12-13 — topic claimed. User-facing behaviour and the internal direction were settled in conversation with the user (2026-12-06 … 12-13); PRD next.

## Files

- `structure.html` — design discussion page (Korean, for the user): overall structure, how the keymap is layered, how one key is resolved, decided and open items.
- Research: `../../research/terminal-focus-shortcuts-2026-12-06.md` — app shortcuts while a terminal pane or a text input has focus (peer practice).

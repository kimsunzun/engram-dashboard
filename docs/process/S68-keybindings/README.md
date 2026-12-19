# S68 — keyboard shortcut system

User-rebindable keyboard shortcuts on top of the command registry: a default keymap table (key + command + area), a user keymap stored apart from settings, focus-area resolution in each window, and LLM commands to list, set and reset bindings. Replaces the single-entry `BINDINGS` table in `src/commands/keybindings.ts` (tracking T-42).

## Status

- 2026-12-13 — topic claimed; PRD and TRD written; PRD+TRD review passed (deep). Canonical ADR: ADR-0505. Implementation waits for the user on TRD §12 "Ask before implementing" (A1–A5).
- 2026-12-20 — A1–A5 decided (A1–A4 by the user, A5 by main from `docs/reference/architecture.md` and `../../research/popup-escape-conventions-2026-12-20.md`); TRD v6 written; delta re-review in progress (round 1–3 fixes applied; picker after-selection focus pending the user).

## Files

- `prd.md` — PRD (R1–R13, AC1–AC9), provisional until the closing report.
- `trd.md` — version 6 · re-review in progress (v5 review passed 2026-12-13) · A1–A5 decided · not implemented.

- `structure.html` — design discussion page (Korean, for the user): overall structure, how the keymap is layered, how one key is resolved, decided and open items.
- Research: `../../research/terminal-focus-shortcuts-2026-12-06.md` — app shortcuts while a terminal pane or a text input has focus (peer practice).

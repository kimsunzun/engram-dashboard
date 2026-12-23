# S68 — keyboard shortcut system

User-rebindable keyboard shortcuts on top of the command registry: a default keymap table (key + command + area), a user keymap stored apart from settings, focus-area resolution in each window, and LLM commands to list, set and reset bindings. Replaces the single-entry `BINDINGS` table in `src/commands/keybindings.ts` (tracking T-42).

## Status

- 2026-12-13 — topic claimed; PRD and TRD written; PRD+TRD review passed (deep). Canonical ADR: ADR-0505. Implementation waits for the user on TRD §12 "Ask before implementing" (A1–A5).
- 2026-12-20 — A1–A5 decided (A1–A4 by the user, A5 by main from `docs/reference/architecture.md` and `../../research/popup-escape-conventions-2026-12-20.md`); TRD v6 written; delta re-review in progress (round 1–3 fixes applied; picker after-selection focus pending the user).
- 2026-12-22 — implemented: U1–U9 committed, each reviewed and through QA; AC1 and AC3–AC7 measured in one final run on the built app (`bb20c56b`), AC8 and AC9 in the unit runs. AC2 (Korean IME) waits for the user's hand check (`docs/unverified-tests.md`). Open user decisions: `docs/tracking.md` T-271 – T-276, T-279.
- 2026-12-23 — master (S25 library screens, S52 agent harness plugins) merged in, `d38b8608`. S25's keys became default rows in two new areas, `libraryScreen` and `presetEditor` (ADR-0538; names pending, `docs/tracking.md` T-285); leftovers = T-286. The area list in the TRD §4-1 predates them.
- Tracking numbers: the commits of this branch up to `1fb7097a` use T-219 – T-231, which other branches had taken meanwhile. They were renumbered on 2026-12-22: T-219 – T-228 → T-250 – T-259, T-230 → T-260, T-231 → T-261; T-229 (the `ask_user` timer test) was closed, fixed by S37 `940cb885`. Renumbered once more on 2026-12-23, because S52 reached master with T-250 – T-268 and `v0.5.0/chore/qa-binding-gaps` holds T-269 and T-270: T-250 – T-263 → T-271 – T-284, in the same order. The commits up to `aa3efb55` use the earlier numbers.

## Files

- `prd.md` — PRD (R1–R13, AC1–AC9), provisional until the closing report.
- `trd.md` — version 6 · Implemented.
- `spec-brief.html` — structure page (Korean, for the user): the design as built, progress, what is left for the user.
- `ime-keylog.html` — a local page that records the keydown values of the Korean IME for T-275 (Korean, for the user; open it in Edge, press the listed keys, copy the record).
- `structure.html` — the design discussion page from before the TRD (Korean, for the user); not updated since.
- Research: `../../research/terminal-focus-shortcuts-2026-12-06.md` — app shortcuts while a terminal pane or a text input has focus (peer practice).

# ADR-0537: Modal keeps one light-dismiss prop, for the agent monitoring picker only

- Status: Accepted (2026-12-22, basis: main's decision when S37 was merged into S68 — it keeps the behaviour both ADR-0518 and ADR-0531 state for the picker)
- Related: Amends ADR-0518 (Modal has no onBackdrop prop) · Amends ADR-0531 (onBackdrop = close) · ADR-0484 (the one Modal) · `docs/reference/settings-ui-conventions.md` rule 12

## Context
Two branches changed modals at the same time. ADR-0518 (S37) removed `Modal`'s `onBackdrop` prop, because a press beside a dialog must not close or answer it, and noted that light-dismiss popups that are not modals, the agent monitoring picker among them, keep closing on an outside press. ADR-0531 (S68) made that same picker render through `Modal`, with `onBackdrop` as its outside-press close. Merged, the picker is a modal and has no prop to close it.

## Decision
`Modal` gets one optional prop, `lightDismiss`, called on a primary-button press on the backdrop. Only the agent monitoring picker uses it. It is for a picker that holds no unsaved input; a dialog does not use it.

## Rejected alternatives
- The picker follows the dialog rule and ignores an outside press — dropped: it would change what both ADRs say the picker does, and it has nothing to lose by closing (grounds: code).
- Bring back `onBackdrop` under its old name — dropped: any dialog could take it up again, which ADR-0518 set out to prevent (grounds: review; weak).
- Move the picker off `Modal` again — dropped: it needs the Tab trap, the inert background and the shortcut pause, and `docs/reference/architecture.md` sends every modal through `Modal` (grounds: code).

## Rationale
The behaviour stays what both decisions describe, and the prop's name says what it is for.

## Consequences / invariants
- A dialog that passes `lightDismiss` breaks `settings-ui-conventions.md` rule 12.
- `guard` does not hold `lightDismiss` back; the two are not used together today, and a modal that needs both must settle that first.

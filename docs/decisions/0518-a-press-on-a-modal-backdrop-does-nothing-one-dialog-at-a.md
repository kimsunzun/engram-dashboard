# ADR-0518: A press on a modal backdrop does nothing, one dialog at a time, and the backdrop dims 30% on trial

- Status: Accepted (2026-12-17, basis: user decisions 2026-12-17 — 「바깥눌러도 닫히지 않게 해 그럼 그냥」, 「최대한 2단으로 안되게 하고」, 「일단 30프로로 해보고」, and for the Remove placement 「진작 그렇게 하지」) · partly replaced by ADR-0537 (Modal has no onBackdrop prop) · partly replaced by ADR-0546 (decision 2 row buttons and decision 3 dimming value)
- Related: Amends ADR-0484 (the backdrop action in decisions 1 and 2) · `docs/reference/settings-ui-conventions.md` (rules 11, 12, Open) · `docs/research/dialog-dimming-and-stacking-2026-12-17.md` · `docs/research/stacked-dialogs-and-dimming-2026-12-16.md` · `src/components/ui/Modal.tsx` · tracking T-222, T-223 · Amended by ADR-0537 (Modal has no onBackdrop prop) · Amended by ADR-0546 (decision 2 row buttons and decision 3 dimming value)

## Context
ADR-0484 let each modal's caller choose a backdrop action: the PC add and edit dialogs closed on a backdrop press and the confirm dialogs and the leave prompt cancelled, so a stray click outside a dialog lost typed text. The shared Modal dimmed the window 55% per modal, and the PC edit dialog's [Remove] opened a confirm dialog on top of it, so two dims stacked. The user asked for no close on an outside press, as few stacked dialogs as possible, and a lighter dim.

## Decision
1. A press on a modal's backdrop never closes or answers it. `Modal` has no `onBackdrop` prop; a dialog closes only by its own buttons and, where the dialog allows it, Esc. The rest of ADR-0484 stands: mousedown outside the box is still default-prevented, the context menu is swallowed and the press does not reach the app beneath. Light-dismiss popups that are not modals (menus, flyouts, the agent monitoring picker) keep closing on an outside press.
2. One dialog at a time: a dialog does not open another dialog on top of itself (settings-ui rule 11). The PC edit dialog loses [Remove]; each Other PCs row gets [Edit] and [Remove], and [Remove] opens one confirm from the page (T-223, built separately).
3. The modal backdrop dims the window rgba(0, 0, 0, 0.3), the WinUI ContentDialog smoke layer value, on trial until the user confirms it in the app.

## Rejected alternatives
- Keep a per-caller backdrop action (ADR-0484 as written) — the user chose no close on an outside press; classic Windows dialogs do not close on an outside press either. Rejected directly by the user.
- Turn the edit dialog into an in-place confirm step instead of a second dialog — no mainstream app found doing it (Windows 11 Bluetooth, macOS Wi-Fi and Chrome search engines put Remove on the row or its menu with one confirm; support.microsoft.com, support.apple.com 102480, support.google.com 95426). Grounds: survey 2026-12-17. Rejected directly by the user.
- Keep stacking the confirm over the edit dialog — WinUI forbids a second ContentDialog per window and Fluent UI calls nested dialogs an anti-pattern (research 2026-12-17). Grounds: code and docs.
- No dimming — the user leaned to it; kept as the alternative if 30% does not look right. Dialogs render inside the window, so a light dim separates them from the page as WinUI does. Weak; open for the user.
- Keep 55% — darker than every surveyed default (HTML 10%, Material 32%, WinUI 30%, Chrome settings 60% being the only darker one). Grounds: code read in source.

## Rationale
Rule 12 is the user's decision. Rule 11 rests on WinUI ("There can only be one ContentDialog open per window at a time"), Fluent UI React v9 ("Don't open nested Dialogs. They are an anti-pattern") and Bootstrap 5.3 ("Nested modals aren't supported"). Light dismiss for pickers: Microsoft "A flyout is a light dismiss container"; VS Code `workbench.quickOpen.closeOnFocusLost` default true. Review of the backdrop change: Claude lead PASS, Codex FIX withdrawn after a follow-up (the picker is not a dialog).

## Consequences / invariants
- A new modal cannot close from its backdrop; tests in `Modal.test.tsx` and each PC dialog test assert that a backdrop press does nothing.
- A new dialog flow that needs a second step changes its own content or closes and opens the next one; any dialog opened from a dialog is a rule 11 departure to record in settings-ui-conventions.
- The dim value lives in `Modal.tsx` only; changing it is the user's call (settings-ui-conventions Open).

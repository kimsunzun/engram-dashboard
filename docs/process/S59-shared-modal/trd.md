# S59 TRD — Shared modal

- Status: draft 2, 2026-12-10. ADR: to write after review — the shared modal and its guard; amends ADR-0468 decision 2 (Deny, ✕ and Esc are held too; no layout-move hold) and replaces the S37 engage rule (TRD M3 as built).

## Scope and PRD
Implements PRD R1–R5. Frontend only; no wire, no persistence, no new UI strings.

## Module boundary
- New `src/components/ui/Modal.tsx` grown from `src/slots/settings/pcLink/PcModal.tsx` (portal to body + `useModalLayer` + backdrop + Tab trap + event isolation + aria + `pauseKeybindings`), keeping its window-size cap with internal scroll (ADR-0429/0431). Callers import the shared one; PcModal goes.
- Props keep what shipped dialogs use: `role`, `labelledBy`, `describedBy`, `onKeyDown` (caller key handling: Confirm's Enter-means-Cancel, busy dialogs ignoring Esc, Approval's first Tab to the plain no), `onEscape?` (shortcut over onKeyDown), `onBackdrop?`, `onTopAgain?` (caller focus on uncover), `initialFocus?` (ref; default the box), `boxRef`, `testId`, size props (`maxWidth` / `fill`), `guard?: boolean`, `guardKey?` (identity: a change restarts the guard — the approval popup passes request + generation so a replacement question in a focused, open popup is held again).
- The Tab trap skips disabled controls (RestoreModal's rule) and a press on non-button content keeps focus (RestoreModal's rule).
- Focus return stays with the hosts (`PcDialogHost`, ApprovalPopup's queue-level return target, RestoreModal has none): Modal does not return focus; that keeps focus from dropping into main between two approval questions.
- Guard, enforced at the modal boundary so no button has to cooperate:
  - one constant `MODAL_GUARD_MS = 1000` in Modal; `peerUi`'s `HOLD_MS` reuses it.
  - attention stamp taken synchronously in the event (not in an effect) on: mount, `guardKey` change, window `focus`, `visibilitychange` to visible, `onTopAgain`; plus `rearm()` from a guard context for a caller's own events (the add dialog's refusal).
  - while held: a capture-phase `click` listener on the box drops activation of any button (keyboard-made clicks included); Esc is dropped before `onKeyDown`/`onEscape`; `onBackdrop` is not called. At 1000 ms everything works (999 / 1000 ms tested).
  - on each attention event a guarded modal moves focus to `initialFocus` (the box by default), so an Enter typed after the hold presses nothing.
  - `useModalGuard()` gives the render-time held flag for styling only.
- Callers: RestoreModal (guard, `initialFocus` = accept, Esc / backdrop do nothing, keeps its focus recovery on uncover and after a failed answer); ApprovalPopup (guard, `guardKey`, box focus, Tab order to the plain no first, two-step "Start fresh", engage state and key swallowing deleted); ConfirmDialog (guard; Enter-means-Cancel via onKeyDown); AddPcDialog (guard + `rearm()` after a refusal; the re-hold on ID change / box move deleted); EditPcDialog (guard as today's holds).
- Kept outside modals: `useGeometry`, `useHold`, `MoveClock` stay for the PC connection tab (`PcConnectionTab.tsx` guarded controls, `RequestCard`).

## Tests
- New `src/components/ui/Modal.test.tsx`: portal + stack, size cap, Esc / backdrop callbacks, default focus on the box, Tab trap skipping disabled, focus kept on non-button press, shortcut pause, guard (held after mount / guardKey change / focus / visibility / top-again / rearm; button click, keyboard activation, Esc and backdrop dropped; released at 1000 ms not 999; off by default; focus back to initialFocus on attention).
- Existing tests move with their behaviour: RestoreModal, PcModal (→ Modal / ConfirmDialog), ApprovalPopup (consecutive questions, relisted request, queue-level focus return, Tab to the plain no, Start fresh), AddPcDialog, EditPcDialog, peerUi, PcConnectionTab (new-ID-key confirm), `src/i18n/koreanRender.test.tsx` (confirm open), `testing/dialogFixtures.tsx`. Engage cases and the add dialog's ID-change / box-move cases are deleted; Cancel-held cases added.
- QA: `npx vitest run src`, `npx tsc --noEmit`; GUI (any PC): with main inactive behind another window, a click on Allow brings main forward and does nothing; after 1 s Allow works; showing main from minimized and from the tray restarts the hold (window `focus` / visibility reaches the page — measure).

## Implementation units
One unit, one coder (all files overlap through the modal).

## Decisions
- D1 The guard is a Modal option, default off; on for the approval popup and restore question (user 2026-12-09) and for the PC confirm / add / edit dialogs (keeps their shipped holds).
- D2 No layout-move hold inside modals (PRD §5a).
- D3 The guard holds every button, Esc and the backdrop alike (PRD §5b).
- D4 Focus return stays with the hosts.
- D5 Non-modal popovers stay out (PRD §2).

## Reference
`docs/reference/architecture.md` frontend rules: one line — modals render through `src/components/ui/Modal.tsx`; `guard` for popups the user did not open or that confirm an irreversible step.

## Review record

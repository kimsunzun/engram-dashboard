# S59 TRD — Shared modal

- Status: draft 1, 2026-12-10. ADR: to write after review (shared modal + guard option).

## Scope and PRD
Implements PRD R1–R5. Frontend only; no wire, no persistence, no new UI strings.

## Module boundary
- New `src/components/ui/Modal.tsx` grown from `src/slots/settings/pcLink/PcModal.tsx` (already portal + `useModalLayer` + backdrop + Tab trap + event isolation + aria + `pauseKeybindings`). PcModal is removed or becomes a thin re-export removed in the same piece; callers import the shared one.
- Props (shape, names final in code): `role` ('dialog' | 'alertdialog'), `labelledBy`, `describedBy`, `onEscape?`, `onBackdrop?`, `initialFocus?` (ref; default the box), `returnFocus` (default on), `guard?: boolean` (default false), children.
- Guard: a context from Modal; `useModalGuard()` returns whether input is held now (render) and a click-time check (`performance.now()` against the last attention stamp, 1000 ms). Attention = mount, window `focus`, `visibilitychange` to visible, `onTopAgain`. Esc is ignored while held. A shared `ModalButton` (or a guarded prop on the existing `Btn`) refuses clicks while held; the guard lives in the modal, not in each dialog.
- Removed: `useGeometry` and the layout-move hold; the approval popup's `engaged` state and its key swallowing; the add dialog's re-hold on ID change / box move. `useHold` stays only if another caller still needs it after the move (coder counts).
- `src/components/layout/RestoreModal.tsx` and `src/slots/settings/pcLink/{ApprovalPopup,AddPcDialog,EditPcDialog,PcModal(ConfirmDialog)}.tsx` render through Modal.

## Tests
- New `src/components/ui/Modal.test.tsx`: portal + stack, Esc / backdrop callbacks, default focus on the box, Tab trap, focus return, shortcut pause, guard (held 1 s after mount / focus / visibility / top-again for buttons and Esc; released after; off by default).
- Existing tests move with their behaviour (RestoreModal, PcModal, ApprovalPopup, AddPcDialog, EditPcDialog, peerUi); engage and layout-move cases are deleted, replaced by guard cases.
- QA: frontend `npx vitest run src`, `npx tsc --noEmit`; GUI scene (any PC): approval popup and restore question ignore a click in the first second.

## Implementation units
One unit, one coder (all files overlap through the modal).

## Decisions
- D1 The guard is a Modal option, default off; on for popups the user did not open (user 2026-12-09).
- D2 No layout-move hold (main, PRD §5).
- D3 Non-modal popovers stay out (PRD §2).

## Reference
`docs/reference/architecture.md` frontend rules: one line that modals use `src/components/ui/Modal.tsx` (guard for popups the user did not open).

## Review record

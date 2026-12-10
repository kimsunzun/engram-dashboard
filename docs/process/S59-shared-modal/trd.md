# S59 TRD — Shared modal

- Status: Implemented 2026-12-10 (draft 4). ADR: to write after review — the shared modal and its guard; amends ADR-0468 decision 2 (Deny, ✕ and Esc are held too; no layout-move hold) and replaces the S37 engage rule (TRD M3 as built).

## Scope and PRD
Implements PRD R1–R5. Frontend only; no wire, no persistence, no new UI strings. Conditional: a shell → page activation event only if QA shows window `focus` / visibility do not reach the page when main is shown from minimized or the tray.

## Module boundary
- New `src/components/ui/Modal.tsx` grown from `src/slots/settings/pcLink/PcModal.tsx` (portal to body + `useModalLayer` + backdrop + Tab trap + event isolation + aria + `pauseKeybindings`), keeping its window-size cap with internal scroll (ADR-0429/0431). Callers import the shared one; PcModal goes.
- Props keep what shipped dialogs use: `role`, `labelledBy`, `describedBy`, `onKeyDown` (caller key handling: Confirm's Enter-means-Cancel, busy dialogs ignoring Esc, Approval's first Tab to the plain no), `onEscape?` (shortcut over onKeyDown), `onBackdrop?`, `onTopAgain?` (caller focus on uncover), `initialFocus?` (ref; default the box), `boxRef`, `testId`, size props (`maxWidth` / `fill`), `guard?: boolean`.
- The Tab trap skips disabled controls. Mouse-down on content keeps its native behaviour (focus, caret, text selection); RestoreModal keeps its own "a press off a button keeps focus" rule as caller policy.
- Focus return stays with the hosts (`PcDialogHost`, ApprovalPopup's queue-level return target, RestoreModal has none): Modal does not return focus; that keeps focus from dropping into main between two approval questions.
- Guard, enforced at the modal boundary so no button has to cooperate:
  - one constant `MODAL_GUARD_MS = 1000` in Modal; `peerUi`'s `HOLD_MS` reuses it.
  - attention stamp taken synchronously in the event (not in an effect) on: mount (the approval popup stays keyed by request + generation, so each question remounts), window `focus`, `visibilitychange` to visible, `onTopAgain`.
  - while held: a capture-phase `click` listener on the box drops activation of any button (keyboard-made clicks included); Esc is dropped before `onKeyDown`/`onEscape`; `onBackdrop` is not called. At 1000 ms everything works (999 / 1000 ms tested).
  - the guard only rearms; it moves no focus. `onAttention` fires after each rearm so the caller places focus: the approval popup puts it on the box (as today); the restore question moves it to accept only when focus is outside the dialog and the dialog can take input (its current recovery).
  - `useModalGuard()` gives the render-time held flag for styling only.
- Callers: RestoreModal (guard, `initialFocus` = accept, Esc / backdrop do nothing, keeps its focus recovery on uncover and after a failed answer, its press-off-a-button rule); ApprovalPopup (guard, captures the queue's original focus target before Modal registers the overlay or moves focus, box focus via onAttention, Tab order to the plain no first, two-step "Start fresh"; engage state and key swallowing deleted); ConfirmDialog, AddPcDialog, EditPcDialog render through Modal with `guard` off and keep their own per-button holds (`useHold` / `useGeometry` / `MoveClock` / `Btn guarded`) and their own uncover focus recovery unchanged — except AddPcDialog drops its re-hold on ID change and on box moves (viewport scroll, ResizeObserver, window resize) and keeps its open, refusal, uncover and window focus / visibility holds — split `useGeometry`'s triggers or give the dialog its own attention clock; the confirm dialogs keep all their holds, resize included.
- Kept: `useGeometry`, `useHold`, `MoveClock` stay for the PC connection tab and the PC dialogs.

## Tests
- New `src/components/ui/Modal.test.tsx`: portal + stack, size cap, Esc / backdrop callbacks, default focus on the box, Tab trap skipping disabled, native mouse-down kept (text selection, field focus), shortcut pause, guard (held after mount / focus / visibility / top-again; button click, keyboard activation, Esc and backdrop dropped; released at 1000 ms not 999; off by default; onAttention called after each rearm; no focus moved by the guard itself).
- Existing tests move with their behaviour: RestoreModal, PcModal (→ Modal / ConfirmDialog), ApprovalPopup (consecutive questions, relisted request, queue-level focus return, Tab to the plain no, Start fresh), AddPcDialog, EditPcDialog, peerUi, PcConnectionTab (new-ID-key confirm), `src/i18n/koreanRender.test.tsx` (confirm open), `testing/dialogFixtures.tsx`. Engage cases are deleted; the add dialog's ID-change / box-move cases are replaced by cases showing ID edits, scroll and resize leave [Add] actionable while focus / visibility still hold it; PC dialog hold, uncover-focus (Add → Try again, Edit → Close) and text-selection tests stay as they are.
- QA: `npx vitest run src`, `npx tsc --noEmit`; GUI (any PC): with main inactive behind another window, a click on Allow brings main forward and does nothing; after 1 s Allow works; showing main from minimized and from the tray restarts the hold (window `focus` / visibility reaches the page). Completion criterion: if a path delivers neither before input, S59 rearms from the shell's show / activation event before it ships.

## Implementation units
One unit, one coder (all files overlap through the modal).

## Decisions
- D1 The guard is a Modal option, default off; on for the approval popup and restore question only (user 2026-12-09); the PC dialogs keep their shipped holds.
- D2 The shared guard has no layout-move hold (PRD §5a); the PC dialogs keep their own holds (AC4 the only change).
- D3 Where it is on, the guard holds every button, Esc and the backdrop alike (PRD §5b).
- D4 Focus return stays with the hosts.
- D5 Non-modal popovers stay out (PRD §2).

## Reference
`docs/reference/architecture.md` frontend rules: one line — modals render through `src/components/ui/Modal.tsx`; `guard` for popups the user did not open.

## Review record
- PRD+TRD review passed 2026-12-10 · full (Claude lead + Codex) · PASS round 4 · reviewed draft 4 at 6dbcea56.

# S59 PRD — Shared modal

## 1. What · why
Every modal in the frontend is hand-rolled (RestoreModal, the PC tab dialogs, the approval popup), each with its own portal, backdrop, focus and key handling. Other sessions are about to add more popups. One shared modal gives them the same behaviour for free. It also carries the input guard the user decided on 2026-12-09 for popups the user did not open: 「입력 1초동안 무시하면 될것같긴한데 이것도 공용팝업 옵션? 같은 느낌으로 하면 될것같은데? 다른곳도 쓰이게」.

## 2. Scope / non-goals
- In: one modal component and its guard option; move RestoreModal, the PC tab dialogs (PcModal, ConfirmDialog, add / edit dialogs) and the approval popup onto it; remove the approval popup's engage rule and the add dialog's re-hold on ID change / box move (user 2026-12-09).
- Out: non-modal popovers and menus (UsageSlot's usage popup, SlotContextMenu, AgentMonitoringPicker) — they close on an outside press and are a separate pattern; the method-row batch apply (S37 follow-up).

## 3. Requirements
- R1 One modal component: renders into the window top layer (portal to body) on the existing modal stack (only the top modal is interactive; the one beneath learns when it is on top again), dims the window, keeps Tab inside, pauses app shortcuts, stops events from reaching the slot beneath, role dialog or alertdialog with labelled-by / described-by.
- R1b Focus return on close stays with the host that opened the modal.
- R2 The caller decides what Esc and a backdrop press do (default: nothing) and where focus starts (default: the dialog box itself, so Enter / Space press no button).
- R3 Input guard option (default off): for 1 s after the modal appears, after the window gains focus or becomes visible, and after it is on top again, clicks on its buttons (close included) and Esc do nothing; then they work normally. Convention: Firefox `security.dialog_enable_delay` = 1000 ms.
- R4 The guard is on for the approval popup and the restore question only. The PC confirm / add / edit dialogs keep their own per-button holds exactly as shipped, except that the add dialog's re-hold on ID change / box move goes (user 2026-12-09).
- R5 The approval popup drops its engage rule (pointer press / Tab before keys work); with the guard it behaves as R3.

## 4. Acceptance
- AC1 A new modal needs no portal, stack, backdrop, trap or shortcut code of its own (the approval popup, restore question and PC dialogs contain none after the move).
- AC2 Approval popup: a click on Allow / Deny / ✕ or Esc within 1 s of it appearing, or of the window coming to the front, does nothing; after 1 s each works; Enter does nothing while focus is on the dialog box.
- AC3 Restore question: same guard; Esc and a backdrop press never close it, before or after the hold.
- AC4 PC add dialog: editing the ID, scrolling or the dialog / window resizing does not lock [Add]; its open hold, its hold after a refusal, its hold when uncovered and its hold when the window comes to the front (focus / visibility) stay.
- AC5 All behaviour the existing modal tests pin (stacking, top-again, focus return, Tab trap, inert, shortcut pause) still holds.

## 5. Open decisions
- None for the user. Main defaults: (a) the shared guard has no layout-move hold (Chromium's move check dropped; user 「심플하게」); buttons that shift with no attention event (refusal line, "more waiting", a gone question) are accepted in the two guarded popups; the PC dialogs' own holds are untouched apart from AC4; (b) the guard holds every button, the close button, Esc and a backdrop action alike in the two popups that use it.

## 6. Risks
- Focus and key regressions in dialogs already shipped on master (S37) — covered by moving the existing tests, not rewriting them.

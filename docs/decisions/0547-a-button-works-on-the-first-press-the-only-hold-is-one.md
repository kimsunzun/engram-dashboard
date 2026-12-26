# ADR-0547: A button works on the first press; the only hold is one second in Modal when a question first shows

- Status: Accepted (2026-12-27, basis: user decision 2026-12-27 「팝업 뜰때 1초 잠깐 막는거 외에 포커스 잃어도 버튼 비활성 안되고 그렇게 하면될듯」 (`docs/conventions/ui-rules.md` R24, R25) + S79 TRD §3 review passed (full, Claude + Codex, third reviewer) 2026-12-27; the multi-click rule, the focus rule and the native dialog are Claude's)
- Related: Amends ADR-0484 (decision 2 when input is held and decision 3 per-button holds of the PC dialogs) · Amends ADR-0506 (decision 3 the held Add button) · ADR-0394 · ADR-0463 (comments in `moveHold.ts`, `peerUi.tsx` and `PcConnectionTab.tsx` cite these two for the page holds; neither record's text names a hold) · ADR-0468 (approval route) · ADR-0518 (one dialog at a time) · ADR-0546 (shared parts) · ADR-0549 (the approval question) · `docs/conventions/ui-rules.md` R16, R21, R24, R25 · `docs/process/S79-chrome-ui/trd.md` (§3) · `src/components/ui/Modal.tsx` · `src/components/ui/modalStack.ts` · `crates/engram-dashboard-platform/src/approval.rs` · tracking T-302

## Context
A press was dropped for 1 s after an "attention" or "move" event, and the window getting the focus was one of them, so the click that brought the window to the front was always dropped on a button that looked enabled (cause read in the code, not traced on screen — T-302). The user met it three times in the two-PC test: [Allow] in the approval popup, [Save] on the Connection methods card, [Add] in the add dialog (user 「추가 버튼 한번 안눌리는 버그 고쳐야될듯. 야 모든 버튼이 다 이상하잖아」). Two mechanisms did it: the `guard` of the shared modal (ADR-0484 decision 2) and the move hold (`moveHold.ts`), which also started on scroll, resize and layout changes.

## Decision
1. **A button works on the first press.** Nothing holds a button because the window got the focus, or because the page scrolled, resized or changed its rows. No button on a page is held, and a dialog the person opened has no hold (user).
2. **The only hold is 1 s in `Modal`**, for a question that came up by itself (the approval popup, the restore question) and for a dialog that comes right after another one (user). `Modal` finds the second case from its own stack, never from a prop. `moveHold.ts`, the `hold` prop of `ConfirmDialog` and every per-screen hold go.
3. **It runs once per question**, from the moment the question is first topmost and the page is visible (not under another modal, window not minimized). It never starts again for that question. A new question shown in a dialog that stays mounted starts it again.
4. **What it holds:** every button and Esc. A press or key begun inside the second does nothing, even when released after it.
5. **Double click:** a dialog that is on top again because the one above it closed is not held again. It only ignores the later clicks of a multi-click (`event.detail > 1`), so the second half of a double click on the upper dialog cannot land on it.
6. **Focus:** a dialog that came up by itself puts the focus on its box, not on a button, also when it resurfaces, so Enter and Space press nothing.
7. **Native approval dialog:** the same second for all its buttons and Esc. Until now only Allow and the third button waited and Deny and Esc worked at once, by a comment in `approval.rs`; no decision record asks for that. Closing the dialog from the program stays possible during the second.

## Rejected alternatives
- **Hold again on window focus, visibility, scroll, resize and layout change (ADR-0484 decision 2 and `moveHold.ts` as built)** — it dropped the first press three times in one test. Grounds: measured (user's test), code. Rejected directly by the user: 「그냥 최초 뜰때만 잠깐 막으면 될것같은데 다른거 필요없이」.
- **Holds per screen or per button (the PC dialogs, the switch, [Save])** — meant only for the buttons that say yes or turn exposure on, but those are the main buttons, so the person met it as every button. Grounds: code (T-302). Rejected directly by the user.
- **A prop that says "this dialog follows another"** — a screen can forget it. Grounds: code (the modal stack already knows).
- **Hold a resurfacing dialog for a full second again** — brings back a lost press on a question already read; ignoring the rest of the multi-click covers the double click. weak (Claude, TRD §3).
- **Leave Deny and Esc of the native dialog free during the second** — the in-app popup already holds them (ADR-0484 decision 4), and one question would behave in two ways. weak (Claude; open for the user).

## Rationale
- The length stays 1000 ms, Firefox's `security.dialog_enable_delay` (ADR-0484 Rationale).
- Trust changes are still answered by a person (ADR-0394): what protects them is that the question is read, and the second covers the moment it appears.

## Consequences / invariants
- Accepted (T-302, R24): a click that brings Engram to the front can land on [Allow] of a popup that came up behind another window.
- No screen writes a hold of its own. A question that appears unasked says so to the shared dialog (`appearedByItself`), and one that changes in place gives a new `questionKey`.
- ADR-0484 decision 1 and the held Deny and Esc of its decision 4 stay. ADR-0506 decision 3 stays except the word "held": [Add] in the add dialog works at once, and the full grouped ID shown there remains the protection.
- Tests: the first press works after a focus change; a press inside the second, or begun in it, does nothing; a covered dialog and a minimized window do not use the second up.

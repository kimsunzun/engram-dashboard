# ADR-0540: The title row stays usable under a modal: move, minimize, maximize and hide work, the tabs do not

- Status: Accepted (2026-12-24, basis: user decision 2026-12-24 (「어쨋든 최소화 이동은 되는게 맞음.」, answering a question that named moving, minimize, maximize and hide) + S72 TRD review passed (full, Claude + Codex) 2026-12-24) · partly replaced by ADR-0580 (decision 1 while a window is full screen)
- Related: Amends ADR-0306 (decision 3) · Amends ADR-0484 (how a press outside the box is blocked) · ADR-0518 (a press on the backdrop never answers) · ADR-0431 (dialog capped by the window) · ADR-0229 (closing main hides) · `docs/process/S72-tray-test-followups/trd.md` D5–D10 · `src/components/ui/Modal.tsx` · `src/components/ui/modalStack.ts` · Amended by ADR-0580 (decision 1 while a window is full screen)

## Context
With the OS frame gone the title row is the only place where the mouse moves or minimizes the window (ADR-0303), and every modal covers it. The user met it with the approval popup, which an agent raises unasked: 「창 띄울때 최소화를 못함. 바를 건들지 못해서」, and 「메인이 이상한곳에 떠있는데 창이 가운데 떠있으면 그걸 누르질 못하잔항」 — with main partly off the screen the popup's buttons are out of reach. ADR-0306 decision 3 had kept the row blocked under the restore question only because reviving it was not a small change.

## Decision
1. Under every modal, the restore question included, the title row still moves the window (also by a press on a tab head, which falls through to the row), maximizes on a double press, and its minimize, maximize / restore and — on main — hide buttons work. Tabs, `+` and settings do not.
2. A pop-out's ✕ stays blocked while a modal is open in it: it would end the window with the dialog's typed input.
3. The modal stack blocks by marking siblings on the path to an element marked `data-modal-live`, not the ancestor of it.
4. The overlay starts below the row, whose current height `TitleRow` publishes as a CSS variable on the document element; the row is dimmed with the rest but takes the pointer.
5. What the overlay did for a press outside the box — keeping the focus in the dialog, no context menu, closing a modal that closes on an outside press — moves to the modal stack, so it covers the row too. The live buttons are out of the Tab order meanwhile.

## Rejected alternatives
- Make the popup draggable — no app found that does (VS Code, Fluent, MUI looked at); moving the window moves the popup. Grounds: research (weak).
- Keep the window blocked, as Win32 modal dialogs and the WinUI ContentDialog do — those dialogs can be moved on their own or block a window the user chose to act in; ours can do neither. Rejected directly by the user.
- Leave close enabled in pop-outs too (VS Code) — loses typed input, and the leave question would be a second dialog. Grounds: code.
- Draw a second set of window buttons inside the overlay — two sets to keep equal, and `components/ui` would depend on `components/layout`. Grounds: code (review).

## Rationale
- VS Code dims its window buttons under a dialog and leaves them working (microsoft/vscode PR 295117). Research: `docs/research/tray-followups-band-title-row-tray-clicks-2026-12-24.md` Part B.

## Consequences / invariants
- An `inert` put on an ancestor of the title row (a page wrapper, `#root`) blocks it again; block through the modal stack only.
- A new part of the title row is blocked unless it carries `data-modal-live`.
- Closing a pop-out by Alt+F4 or the taskbar, and the tray's Close windows, still end a window with an open dialog.

// The add and edit dialogs of the PC connection tab (PRD R6 · R6a) — the seam the tab opens them through.
// ★Promise to the tab★: the tab sets `request` when "Add another PC", a row's [Edit] or an [Add] in ④ is pressed and clears it when
//   `onClose` is called; `PcDialogHost` renders the dialog for `request`. This host renders nothing yet — the dialogs are built in
//   their own unit, which replaces `PcDialogHost` and keeps this request shape (or changes the tab with it).
// ★Promise of the dialogs★ (as the tab's new-ID-key confirm, `NewKeyConfirm` in `PcConnectionTab.tsx`): each renders in the window's
//   top layer through a portal, never inside the slot (ADR-0429), capped at the window with its own scroll (ADR-0431); while one is
//   open the rest of the window is inert (also a portal mounted while it is open), through this window's modal stack
//   (`components/ui/modalStack.ts` `useModalLayer`): only the topmost modal applies inert — to the app and to the overlays of the
//   modals beneath it — and when it closes the next one down applies it again; main's approval popup (`ApprovalPopup.tsx`) registers
//   on the same stack and, being the newest, is on top. The shortcut dispatcher is paused with a hold of its
//   own (`pauseKeybindings` — released on close) and Tab stays inside. A portal's events still bubble up the React tree to the slot's
//   `LayoutLeaf` (click focus, the right-click slot menu), so the overlay stops click, context menu, mouse, pointer and key events.
//   A press on the backdrop cancels with its mousedown default prevented — otherwise the browser moves the focus to the body after
//   the dialog gave it back to its opener.
//   Values edited in a dialog follow the tab's rule: no control turns exposure on while a typed value is unconfirmed — a switch
//   never carries a draft; Apply / Save send only the values on screen, Undo drops them. The add
//   dialog's [Add] — the trust-changing step behind the unheld "Add another PC", nearby [Add] and tried-to-connect [Add] — is held
//   for HOLD_MS (`useHold` + the click-time move stamp) after the dialog opens and after its prefill changes, and the dialog shows the
//   full grouped ID (`groupId`) of the PC it adds.

import type { PeerState } from '../../../../crates/engram-dashboard-protocol/bindings/PeerState'

/** What the tab asks for: the add dialog, empty or prefilled from a nearby PC or a PC that tried to connect, or one PC's edit dialog. */
export type PcDialogRequest =
  | { kind: 'add'; prefill?: { id: string; name: string | null } }
  | { kind: 'edit'; id: string }

export interface PcDialogHostProps {
  /** `null` = no dialog. A new object for every press, so pressing again asks again. */
  request: PcDialogRequest | null
  state: PeerState
  onClose: () => void
}

export function PcDialogHost(_props: PcDialogHostProps) {
  return null
}

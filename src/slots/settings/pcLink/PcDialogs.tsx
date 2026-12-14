// The add and edit dialogs of the PC connection tab (PRD R6 · R6a) — the seam the tab opens them through.
// ★Promise to the tab★: the tab sets `request` when "Add another PC", a row's [Edit] or an [Add] in ④ is pressed and clears it when
//   `onClose` is called; `PcDialogHost` renders the dialog for `request` (`AddPcDialog.tsx`, `EditPcDialog.tsx` — each a modal of
//   the shared `Modal`). ★Every request is a new dialog★: a new object (a new press) remounts it, so typed values, the add dialog's wait and
//   its hold start again — a changed prefill is held again.
// ★Render it under the panel's `RemoveGuards`★ (`PcConnectionTab.tsx`): the edit dialog reaches its PC's Remove guard through
//   `PcRemovalContext` and throws without it.
// ★The focus goes back to what had it when the dialog opened★ (the button that opened it), after the dialog is gone and the window is
//   no longer inert — if that element is still there.

import { useEffect, useRef } from 'react'

import type { PeerState } from '../../../../crates/engram-dashboard-protocol/bindings/PeerState'
import { AddPcDialog } from './AddPcDialog'
import { EditPcDialog } from './EditPcDialog'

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

export function PcDialogHost({ request, state, onClose }: PcDialogHostProps) {
  // One number per request object — the dialog's key.
  const shown = useRef<{ request: PcDialogRequest | null; key: number }>({ request: null, key: 0 })
  const returnTo = useRef<Element | null>(null)
  if (shown.current.request !== request) {
    // Read in render, before the dialog's modal layer makes the opener inert (and drops its focus).
    if (shown.current.request === null && request !== null) returnTo.current = document.activeElement
    shown.current = { request, key: shown.current.key + 1 }
  }
  const open = request !== null
  useEffect(() => {
    if (open) return
    const el = returnTo.current
    returnTo.current = null
    if (el instanceof HTMLElement && el !== document.body && el.isConnected && el.closest('[inert]') === null) el.focus()
  }, [open])
  if (request === null) return null
  return request.kind === 'add' ? (
    <AddPcDialog key={shown.current.key} prefill={request.prefill} state={state} onClose={onClose} />
  ) : (
    <EditPcDialog key={shown.current.key} id={request.id} state={state} onClose={onClose} />
  )
}

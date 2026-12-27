// The add and edit dialogs of the PC connection tab (PRD R6 · R6a) — the seam the tab opens them through.
// ★Promise to the tab★: the tab sets `request` when [Add PC], Edit… of a row's ⋮ menu or an [Add] of a PC nearby or asking is pressed and clears it when
//   `onClose` is called; `PcDialogHost` renders the dialog for `request` (`AddPcDialog.tsx`, `EditPcDialog.tsx` — each a modal of
//   the shared `Modal`). ★Every request is a new dialog★: a new object (a new press) remounts it, so typed values and the add dialog's wait
//   start again.
// ★The focus goes back to what had it when the dialog opened★ (the button that opened it, or its menu), after the dialog is gone — if that element
//   is still there and may take it (`mayTakeFocus`: not while another modal is open over it).

import { useEffect, useRef } from 'react'

import type { PeerState } from '../../../../crates/engram-dashboard-protocol/bindings/PeerState'
import { mayTakeFocus } from '../../../components/ui/modalStack'
import { AddPcDialog } from './AddPcDialog'
import { AddPhoneDialog } from './AddPhoneDialog'
import { EditPcDialog } from './EditPcDialog'
import { RenamePhoneDialog } from './RenamePhoneDialog'

/** What the tab asks for: the add dialog, empty or prefilled from a nearby PC or a PC that tried to connect, one PC's edit dialog, or a phone's. */
export type PcDialogRequest =
  | { kind: 'add'; prefill?: { id: string; name: string | null } }
  | { kind: 'edit'; id: string }
  /** A phone that asked to connect. */
  | { kind: 'addPhone'; id: string }
  | { kind: 'renamePhone'; id: string }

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
    if (mayTakeFocus(el)) el.focus()
  }, [open])
  if (request === null) return null
  const { key } = shown.current
  switch (request.kind) {
    case 'add':
      return <AddPcDialog key={key} prefill={request.prefill} state={state} onClose={onClose} />
    case 'edit':
      return <EditPcDialog key={key} id={request.id} state={state} onClose={onClose} />
    case 'addPhone':
      return <AddPhoneDialog key={key} id={request.id} state={state} onClose={onClose} />
    case 'renamePhone':
      return <RenamePhoneDialog key={key} id={request.id} state={state} onClose={onClose} />
  }
}

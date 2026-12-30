// The add and edit dialogs of the PC connection tab (PRD R6 · R6a) — the seam the tab opens them through.
// ★Promise to the tab★: the tab sets `request` when [Add PC], Edit… of a row's ⋮ menu or an [Add] of a PC nearby or asking is pressed and clears it when
//   `onClose` is called; `PcDialogHost` renders the dialog for `request` (`AddPcDialog.tsx`, `EditPcDialog.tsx` — each a modal of
//   the shared `Modal`). ★Every request is a new dialog★: a new object (a new press) remounts it, so typed values and the add dialog's wait
//   start again.

import { useRef, type RefObject } from 'react'

import type { PeerState } from '../../../../crates/engram-dashboard-protocol/bindings/PeerState'
import { useDialogReturn } from '../../../components/ui/useDialogReturn'
import { AddPcDialog } from './AddPcDialog'
import { AddPhoneDialog } from './AddPhoneDialog'
import { EditPcDialog } from './EditPcDialog'
import { PC_REMOVAL, PHONE_REMOVAL, rowOrHeir } from './removal'
import { ASKING_REVIEW, sectionOf } from './rowParts'
import { RenamePhoneDialog } from './RenamePhoneDialog'

/** What the tab asks for: the add dialog, empty or prefilled from a nearby PC or a PC that tried to connect, one PC's edit dialog, or a phone's. */
export type PcDialogRequest =
  /** `asking` = the PC asked to connect: the list it was chosen in has closed for this dialog. */
  | { kind: 'add'; prefill?: { id: string; name: string | null }; asking?: boolean }
  | { kind: 'edit'; id: string }
  /** A phone that asked to connect. */
  | { kind: 'addPhone'; id: string }
  | { kind: 'renamePhone'; id: string }

export interface PcDialogHostProps {
  /** `null` = no dialog. A new object for every press, so pressing again asks again. */
  request: PcDialogRequest | null
  state: PeerState
  /** The page the dialogs are about: on it the focus finds the row when what had it has gone. Every page gives it. */
  page?: RefObject<HTMLElement | null>
  onClose: () => void
}

/** The row a request is about, or makes: its list, and the ID in it. */
function rowOf(request: PcDialogRequest) {
  const list = request.kind === 'add' || request.kind === 'edit' ? PC_REMOVAL : PHONE_REMOVAL
  return { list, id: request.kind === 'add' ? (request.prefill?.id ?? null) : request.id }
}

export function PcDialogHost({ request, state, page, onClose }: PcDialogHostProps) {
  // One number per request object — the dialog's key.
  const shown = useRef<{ request: PcDialogRequest | null; key: number }>({ request: null, key: 0 })
  if (shown.current.request !== request) shown.current = { request, key: shown.current.key + 1 }
  const about = useRef<ReturnType<typeof rowOf> | null>(null)
  if (request !== null) about.current = rowOf(request)
  // One of those that ask was chosen in a list that has closed: the focus goes to that list's button. A nearby PC that was added takes the [Add] that
  //   opened the dialog away: it goes to its new row.
  const chosen = request?.kind === 'addPhone' || (request?.kind === 'add' && request.asking === true)
  useDialogReturn(request !== null, {
    opener: chosen && page ? sectionOf(page, ASKING_REVIEW) : null,
    fallback: () => (page && about.current ? rowOrHeir(page, about.current.list, about.current.id) : null),
  })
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

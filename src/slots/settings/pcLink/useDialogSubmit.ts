// The send of a form dialog about a PC or a phone (`AddPhoneDialog`, `RenamePhoneDialog`, `EditPcDialog`, the phone's `PhonePcDialog`): one command or a
//   few on one lock group (settings-ui rule 6), and what came of it. The dialog keeps its fields, its texts and what may be sent.
// ★An answer closes the dialog; anything else keeps it★ with its line under the fields (failure-reporting rule a). ★No answer in time infers nothing★: the
//   line says the change may have been made, and the button is on again.
// ★While it waits, Esc and a phone's Back do nothing★ — a stray key must not hide the outcome. The way-out button stays on: it takes nothing back, and a
//   failure that comes after it is said in the popup (`daemonWait.tsx`), never in the next dialog.
// Not for `AddPcDialog` (it goes on to wait for the new PC, and a pushed list can answer for the command) nor for the confirms of `removal.tsx` (their wait
//   outlives the dialog).
// ★While the page is blocked nothing is sent★ (`pageBlock.ts`): the button is off and the dialog keeps what was typed; its `DialogLine` says why.
// ADR-0547

import { useEffect, useRef, useState, type RefObject } from 'react'

import { useDaemonWait, type DaemonWait } from '../../../components/ui/daemonWait'
import type { DialogProps } from '../../../components/ui/Dialog'
import { useBlocked } from './pageBlock'
import { noticeOfFailure, useForgetNotice, type Notice } from './peerUi'

const SEND = 'send'

export interface DialogSubmitOptions {
  /** Sends what is on screen; `null` = it cannot be sent, and the button is off. Its rejection is tagged (`peerCall`). */
  send: (() => Promise<unknown>) | null
  onClose: () => void
  /** After a refusal, whose line shows by then: more to do on the same lock group. */
  onRefused?: (wait: DaemonWait) => Promise<void>
  /** Set as the dialog closes because the list shows what it sent: the refusal of a repeat that comes after that is nobody's failure. */
  landed?: RefObject<boolean>
}

export interface DialogSubmit {
  waiting: boolean
  /** What the last send came to while the dialog stays; goes with the next one. */
  notice: Notice | undefined
  /** For a field that changed: the line is about what was sent before. */
  clearNotice: () => void
  /** Something was sent, so leaving takes nothing back: [Cancel] is [Close] from then on. */
  sent: boolean
  /** For the `Dialog`. */
  dialog: Pick<DialogProps, 'onEscape' | 'onBack'>
  /** For its `SendButton`. */
  button: { wait: DaemonWait; tag: string; disabled: boolean; onClick: () => void }
}

export function useDialogSubmit({ send, onClose, onRefused, landed }: DialogSubmitOptions): DialogSubmit {
  // ADR-0607 decision 6: in an open dialog the failure stays in the dialog.
  const wait = useDaemonWait({ saidBy: ({ there }) => there || landed?.current === true })
  const [notice, setNotice] = useState<Notice | undefined>(undefined)
  const [sent, setSent] = useState(false)
  const blocked = useBlocked()
  useForgetNotice(notice, () => setNotice(undefined))
  const mounted = useRef(false)
  useEffect(() => {
    mounted.current = true
    return () => {
      mounted.current = false
    }
  }, [])

  const submit = async () => {
    if (send === null || blocked) return
    const result = await wait.run(
      () => {
        setNotice(undefined)
        setSent(true)
        return send()
      },
      SEND,
    )
    if ('busy' in result || !mounted.current) return
    if ('ok' in result) {
      onClose()
    } else {
      setNotice(noticeOfFailure(result))
      if ('failed' in result) await onRefused?.(wait)
    }
  }

  return {
    waiting: wait.waiting,
    notice,
    clearNotice: () => setNotice(undefined),
    sent,
    dialog: {
      onEscape: () => {
        if (!wait.waiting) onClose()
      },
      onBack: wait.waiting ? 'must-answer' : onClose,
    },
    button: { wait, tag: SEND, disabled: send === null || blocked, onClick: () => void submit() },
  }
}

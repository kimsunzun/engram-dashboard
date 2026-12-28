// The one place of the dialog about the phone's PC: the settings, the empty screen and the band all open it (`phoneLinkStore` `openDialog`), and only the first
//   is always there.

import { useEffect, useRef } from 'react'

import { useDialogReturn } from '../../../components/ui/useDialogReturn'
import { usePhoneLinkStore } from '../../../store/phoneLinkStore'
import { PhonePcDialog } from './PhonePcDialog'

export function PhoneLinkDialogHost() {
  const dialog = usePhoneLinkStore(s => s.dialog)
  const link = usePhoneLinkStore(s => s.link)
  const close = usePhoneLinkStore(s => s.closeDialog)
  const shown = useRef<{ dialog: typeof dialog; key: number; pc: NonNullable<typeof link>['pc'] }>({ dialog: null, key: 0, pc: null })
  if (shown.current.dialog !== dialog) {
    // The PC as it was when Edit… was pressed: what is typed stays while the state changes under it.
    shown.current = { dialog, key: shown.current.key + 1, pc: dialog?.kind === 'edit' ? (link?.pc ?? null) : null }
  }
  // Edit… is about one PC: when the phone uses another one by now, saving would put the old one back.
  const outdated = dialog?.kind === 'edit' && link !== null && link.pc?.id !== shown.current.pc?.id
  useEffect(() => {
    if (outdated) close()
  }, [outdated, close])
  useDialogReturn(dialog !== null)
  if (dialog === null || link === null || outdated) return null
  return <PhonePcDialog key={shown.current.key} pc={shown.current.pc} ownId={link.id} onClose={close} />
}

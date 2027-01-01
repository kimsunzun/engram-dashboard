// The one step that lets a phone in: the person compares the whole ID with the one the phone shows, gives it a name and presses [Add] (ADR-0552). The
//   phone asked first and its key was proven on that link, so the ID is not typed here.
// ★[Add] works on the first press★ (ADR-0547). After no answer (`useDialogSubmit.ts`) a repeat is safe — an add that landed is refused as already
//   listed — and the state that lists the phone closes the dialog.

import { useEffect, useRef, useState } from 'react'

import type { PeerState } from '../../../../crates/engram-dashboard-protocol/bindings/PeerState'
import { runAsHuman } from '../../../commands/registry'
import { Button } from '../../../components/ui/Button'
import { Dialog } from '../../../components/ui/Dialog'
import { ReadOnlyValue, TextField } from '../../../components/ui/Field'
import { SendButton } from '../../../components/ui/SendButton'
import { t } from '../../../i18n'
import { useLanguage } from '../../../i18n/react'
import { phoneNameError } from './pcName'
import { DialogLine, groupId, Outside, peerCall, refusedAt } from './peerUi'
import { useDialogSubmit } from './useDialogSubmit'

export function AddPhoneDialog({ id, state, onClose }: { id: string; state: PeerState; onClose: () => void }) {
  useLanguage()
  const [nameText, setNameText] = useState('')
  const nameField = useRef<HTMLInputElement>(null)
  useEffect(() => nameField.current?.focus(), [])

  // Its row in the list says the rest.
  const listed = state.phones?.some(phone => phone.id === id) === true
  const landed = useRef(false)
  useEffect(() => {
    if (!listed) return
    landed.current = true
    onClose()
  }, [listed]) // eslint-disable-line react-hooks/exhaustive-deps

  const name = nameText.trim()
  const nameError = phoneNameError(name)
  const add = useDialogSubmit({
    // As for a PC, an empty name is the ID end.
    send: nameError !== null ? null : () => peerCall('phoneAdd', () => runAsHuman('phones.add', { id, name: name === '' ? id.slice(-8) : name })),
    onClose,
    landed,
  })
  const refused = refusedAt(add.notice)
  const refusedName = refused?.field === 'name' ? refused.words : null

  return (
    <Dialog
      testId="phone-add-overlay"
      title={t('phones.addTitle')}
      maxWidth={440}
      {...add.dialog}
      actions={
        <>
          <Button testId="phone-add-close" onClick={onClose}>
            {add.sent ? t('pcLink.close') : t('peers.cancel')}
          </Button>
          <SendButton {...add.button} kind="main" testId="phone-add-submit" label={t('pcLink.add')} busyLabel={t('pcLink.adding')} />
        </>
      }
    >
      <p>{t('phones.addHint')}</p>
      <ReadOnlyValue label={t('pcLink.id')} testId="phone-add-id">
        <Outside mono>{groupId(id)}</Outside>
      </ReadOnlyValue>
      <TextField
        ref={nameField}
        testId="phone-add-name"
        label={t('pcLink.name')}
        help={refusedName === null && t('phones.nameHelp')}
        placeholder={id.slice(-8)}
        readOnly={add.waiting}
        value={nameText}
        error={nameError !== null ? t(nameError) : refusedName}
        onChange={e => {
          setNameText(e.target.value)
          add.clearNotice()
        }}
      />
      <DialogLine notice={refusedName !== null ? undefined : add.notice} />
    </Dialog>
  )
}

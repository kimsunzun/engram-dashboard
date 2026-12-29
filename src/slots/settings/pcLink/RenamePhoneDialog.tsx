// The name of one listed phone (its row's Rename…). A connection it has stays.

import { useEffect, useRef, useState } from 'react'

import type { PeerState } from '../../../../crates/engram-dashboard-protocol/bindings/PeerState'
import { runAsHuman } from '../../../commands/registry'
import { Button } from '../../../components/ui/Button'
import { Dialog } from '../../../components/ui/Dialog'
import { TextField } from '../../../components/ui/Field'
import { SendButton } from '../../../components/ui/SendButton'
import { t } from '../../../i18n'
import { useLanguage } from '../../../i18n/react'
import { phoneNameError } from './pcName'
import { DialogLine, peerCall, refusedAt, Sentence } from './peerUi'
import { useDialogSubmit } from './useDialogSubmit'

export function RenamePhoneDialog({ id, state, onClose }: { id: string; state: PeerState; onClose: () => void }) {
  useLanguage()
  const phone = state.phones?.find(listed => listed.id === id)
  // The name the title keeps once the phone has gone.
  const lastName = useRef(phone?.name ?? '')
  if (phone !== undefined) lastName.current = phone.name
  const [nameText, setNameText] = useState(phone?.name ?? '')
  const nameField = useRef<HTMLInputElement>(null)
  const closeButton = useRef<HTMLButtonElement>(null)
  useEffect(() => nameField.current?.focus(), [])
  const gone = phone === undefined
  // [Save] goes with the phone, and the focus must not go with it to the body.
  useEffect(() => {
    if (gone) closeButton.current?.focus()
  }, [gone])

  const name = nameText.trim()
  const nameError = phoneNameError(name)
  const save = useDialogSubmit({
    send:
      gone || name === '' || name === phone.name || nameError !== null
        ? null
        : () => peerCall('phoneRename', () => runAsHuman('phones.rename', { id, name })),
    onClose,
  })
  const refused = refusedAt(save.notice)
  const refusedName = refused?.field === 'name' ? refused.words : null

  return (
    <Dialog
      testId="phone-rename-overlay"
      title={<Sentence text={t('phones.renameTitle', { name: '{name}' })} values={{ name: lastName.current }} />}
      maxWidth={440}
      // Gone while another dialog stood over this one, where the focus could not be placed.
      onTopAgain={() => {
        if (gone) closeButton.current?.focus()
      }}
      {...save.dialog}
      actions={
        <>
          <Button ref={closeButton} testId="phone-rename-close" onClick={onClose}>
            {gone || save.sent ? t('pcLink.close') : t('peers.cancel')}
          </Button>
          {!gone && <SendButton {...save.button} kind="main" testId="phone-rename-save" label={t('peers.save')} busyLabel={t('pcLink.saving')} />}
        </>
      }
    >
      <div className="pt-2.5">
        <TextField
          ref={nameField}
          testId="phone-rename-name"
          label={t('pcLink.name')}
          help={refusedName === null && t('phones.nameHelp')}
          readOnly={gone || save.waiting}
          value={nameText}
          error={!gone && (nameError !== null ? t(nameError) : refusedName)}
          onChange={e => {
            setNameText(e.target.value)
            save.clearNotice()
          }}
        />
      </div>
      {gone && (
        <p role="alert" data-testid="phone-rename-gone">
          {t('phones.gone')}
        </p>
      )}
      <DialogLine notice={refusedName !== null ? undefined : save.notice} />
    </Dialog>
  )
}

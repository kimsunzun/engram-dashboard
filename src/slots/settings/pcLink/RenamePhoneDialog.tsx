// The name of one listed phone (its row's Rename…). A connection it has stays.

import { useEffect, useRef, useState } from 'react'

import type { PeerState } from '../../../../crates/engram-dashboard-protocol/bindings/PeerState'
import { runAsHuman } from '../../../commands/registry'
import { Button } from '../../../components/ui/Button'
import { useDaemonWait } from '../../../components/ui/daemonWait'
import { Dialog } from '../../../components/ui/Dialog'
import { TextField } from '../../../components/ui/Field'
import { t } from '../../../i18n'
import { useLanguage } from '../../../i18n/react'
import { phoneNameError } from './pcName'
import { NoticeLine, peerCall, SendButton, Sentence, type Notice } from './peerUi'

export function RenamePhoneDialog({ id, state, onClose }: { id: string; state: PeerState; onClose: () => void }) {
  useLanguage()
  const phone = state.phones?.find(listed => listed.id === id)
  // The name the title keeps once the phone has gone.
  const lastName = useRef(phone?.name ?? '')
  if (phone !== undefined) lastName.current = phone.name
  const [nameText, setNameText] = useState(phone?.name ?? '')
  const [notice, setNotice] = useState<Notice | undefined>(undefined)
  const [sent, setSent] = useState(false)
  const wait = useDaemonWait()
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
  const save = async () => {
    const result = await wait.run(
      () => {
        setNotice(undefined)
        setSent(true)
        return peerCall('phoneRename', () => runAsHuman('phones.rename', { id, name }))
      },
      'save',
      { noAnswerLabel: 'pcLink.noAnswerChange' },
    )
    if ('busy' in result) return
    if ('ok' in result) onClose()
    else setNotice('noAnswer' in result ? { kind: 'line', key: 'pcLink.noAnswerChange' } : result.failed)
  }

  return (
    <Dialog
      testId="phone-rename-overlay"
      title={<Sentence text={t('phones.renameTitle', { name: '{name}' })} values={{ name: lastName.current }} />}
      maxWidth={440}
      onEscape={() => {
        if (!wait.waiting) onClose()
      }}
      onBack={wait.waiting ? 'must-answer' : onClose}
      actions={
        <>
          <Button ref={closeButton} testId="phone-rename-close" onClick={onClose}>
            {gone || sent ? t('pcLink.close') : t('peers.cancel')}
          </Button>
          {!gone && (
            <SendButton
              kind="main"
              testId="phone-rename-save"
              wait={wait}
              tag="save"
              disabled={name === '' || name === phone.name || nameError !== null}
              label={t('peers.save')}
              busyLabel={t('pcLink.saving')}
              onClick={() => void save()}
            />
          )}
        </>
      }
    >
      <div className="pt-2.5">
        <TextField
          ref={nameField}
          testId="phone-rename-name"
          label={t('pcLink.name')}
          help={t('phones.nameHelp')}
          readOnly={gone || wait.waiting}
          value={nameText}
          error={!gone && nameError !== null && t(nameError)}
          onChange={e => {
            setNameText(e.target.value)
            setNotice(undefined)
          }}
        />
      </div>
      {gone && (
        <p role="alert" data-testid="phone-rename-gone">
          {t('phones.gone')}
        </p>
      )}
      <NoticeLine notice={notice} />
    </Dialog>
  )
}

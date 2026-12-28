// The one step that lets a phone in: the person compares the whole ID with the one the phone shows, gives it a name and presses [Add] (ADR-0552). The
//   phone asked first and its key was proven on that link, so the ID is not typed here.
// ★[Add] works on the first press★ (ADR-0547) and waits on one lock group (settings-ui rule 6). ★No answer in time infers nothing★: the dialog stays
//   with its line, a repeat is safe (an add that landed is refused as already listed), and the state that lists the phone closes it.

import { useEffect, useRef, useState } from 'react'

import type { PeerState } from '../../../../crates/engram-dashboard-protocol/bindings/PeerState'
import { runAsHuman } from '../../../commands/registry'
import { Button } from '../../../components/ui/Button'
import { useDaemonWait } from '../../../components/ui/daemonWait'
import { Dialog } from '../../../components/ui/Dialog'
import { TextField } from '../../../components/ui/Field'
import { t } from '../../../i18n'
import { useLanguage } from '../../../i18n/react'
import { ReadOnlyValue } from './dialogParts'
import { phoneNameError } from './pcName'
import { groupId, NoticeLine, Outside, peerCall, SendButton, type Notice } from './peerUi'

export function AddPhoneDialog({ id, state, onClose }: { id: string; state: PeerState; onClose: () => void }) {
  useLanguage()
  const [nameText, setNameText] = useState('')
  const [notice, setNotice] = useState<Notice | undefined>(undefined)
  const [sent, setSent] = useState(false)
  const wait = useDaemonWait()
  const nameField = useRef<HTMLInputElement>(null)
  useEffect(() => nameField.current?.focus(), [])

  // Its row in the list says the rest.
  const listed = state.phones?.some(phone => phone.id === id) === true
  useEffect(() => {
    if (listed) onClose()
  }, [listed]) // eslint-disable-line react-hooks/exhaustive-deps

  const name = nameText.trim()
  const nameError = phoneNameError(name)
  const add = async () => {
    const result = await wait.run(
      () => {
        setNotice(undefined)
        setSent(true)
        // As for a PC, an empty name is the ID end.
        return peerCall('phoneAdd', () => runAsHuman('phones.add', { id, name: name === '' ? id.slice(-8) : name }))
      },
      'add',
      { noAnswerLabel: 'pcLink.noAnswerChange' },
    )
    if ('busy' in result) return
    if ('ok' in result) onClose()
    else setNotice('noAnswer' in result ? { kind: 'line', key: 'pcLink.noAnswerChange' } : result.failed)
  }

  return (
    <Dialog
      testId="phone-add-overlay"
      title={t('phones.addTitle')}
      maxWidth={440}
      onEscape={() => {
        if (!wait.waiting) onClose()
      }}
      onBack={wait.waiting ? 'must-answer' : onClose}
      actions={
        <>
          <Button testId="phone-add-close" onClick={onClose}>
            {sent ? t('pcLink.close') : t('peers.cancel')}
          </Button>
          <SendButton
            kind="main"
            testId="phone-add-submit"
            wait={wait}
            tag="add"
            disabled={nameError !== null}
            label={t('pcLink.add')}
            busyLabel={t('pcLink.adding')}
            onClick={() => void add()}
          />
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
        help={t('phones.nameHelp')}
        placeholder={id.slice(-8)}
        readOnly={wait.waiting}
        value={nameText}
        error={nameError !== null && t(nameError)}
        onChange={e => {
          setNameText(e.target.value)
          setNotice(undefined)
        }}
      />
      <NoticeLine notice={notice} />
    </Dialog>
  )
}

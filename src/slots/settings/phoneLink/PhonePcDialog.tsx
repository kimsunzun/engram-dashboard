// The phone's PC: adding it, or changing its name and address. ★How a phone comes to be let in is not here★: it is asked for by connecting, the band shows
//   how that stands, and the PC decides (ADR-0552).
// ★Another ID is another PC★, so it cannot be changed here: that is Remove and Add.
// The shell checks every value (`read_pc` in `mobile/link/mod.rs`); only what a person gets wrong most is said here first, in the page's words. A refusal has
//   changed nothing: it shows in the dialog and the fields stay.
// Always one lock group, though a change is only a file to write: it waits for the old link's end.

import { useEffect, useRef, useState } from 'react'

import type { PhoneLinkPc } from '../../../../src-tauri/bindings/PhoneLinkPc'
import { runAsHuman } from '../../../commands/registry'
import { Button } from '../../../components/ui/Button'
import { useDaemonWait } from '../../../components/ui/daemonWait'
import { Dialog } from '../../../components/ui/Dialog'
import { TextArea, TextField } from '../../../components/ui/Field'
import { t } from '../../../i18n'
import { useLanguage } from '../../../i18n/react'
import { parsePeerId } from '../pcLink/AddPcDialog'
import { ReadOnlyValue } from '../pcLink/dialogParts'
import { groupId, NoticeLine, Outside, peerCall, SendButton, Sentence, type Notice } from '../pcLink/peerUi'

/** `MAX_PC_NAME_CHARS` in `mobile/link/mod.rs`. */
export const MAX_NAME_CHARS = 64

/** An ID as its field shows it: in groups of four once it is whole, so it can be compared. */
function idShown(text: string): string {
  const id = parsePeerId(text)
  return id === null ? text : groupId(id)
}

/** `pc` = the one to edit; `null` = add one. */
export function PhonePcDialog({ pc, ownId, onClose }: { pc: PhoneLinkPc | null; ownId: string | null; onClose: () => void }) {
  useLanguage()
  const [idText, setIdText] = useState('')
  const [nameText, setNameText] = useState(pc?.name ?? '')
  const [addressText, setAddressText] = useState(pc?.address ?? '')
  const [notice, setNotice] = useState<Notice | undefined>(undefined)
  const wait = useDaemonWait()
  const idField = useRef<HTMLTextAreaElement>(null)
  const nameField = useRef<HTMLInputElement>(null)
  useEffect(() => (pc === null ? idField.current : nameField.current)?.focus(), []) // eslint-disable-line react-hooks/exhaustive-deps

  const id = pc?.id ?? parsePeerId(idText)
  const idError = pc !== null || idText.trim() === '' ? null : id === null ? t('pcLink.badId') : id === ownId ? t('phone.ownId') : null
  const name = nameText.trim()
  const tooLong = [...name].length > MAX_NAME_CHARS
  const unchanged = pc !== null && name === pc.name && addressText.trim() === (pc.address ?? '')

  const save = async () => {
    if (id === null) return
    const result = await wait.run(
      () => {
        setNotice(undefined)
        // An empty name is the ID end, as on the PC.
        const args = { id, name: name === '' ? id.slice(-8) : name, address: addressText }
        return peerCall(pc === null ? 'add' : 'phonePcEdit', () => runAsHuman('phoneLink.setPc', args))
      },
      'save',
    )
    if ('ok' in result) onClose()
    else if ('failed' in result) setNotice(result.failed)
  }

  const typed = (set: (text: string) => void) => (e: { target: { value: string } }) => {
    set(e.target.value)
    setNotice(undefined)
  }
  return (
    <Dialog
      testId="phone-pc-overlay"
      title={pc === null ? t('pcLink.addPc') : <Sentence text={t('pcLink.editTitle', { name: '{name}' })} values={{ name: pc.name }} />}
      maxWidth={440}
      onEscape={() => {
        if (!wait.waiting) onClose()
      }}
      onBack={wait.waiting ? 'must-answer' : onClose}
      actions={
        <>
          <Button testId="phone-pc-close" onClick={onClose}>
            {t('peers.cancel')}
          </Button>
          <SendButton
            kind="main"
            testId="phone-pc-save"
            wait={wait}
            tag="save"
            disabled={id === null || idError !== null || tooLong || unchanged}
            label={pc === null ? t('pcLink.add') : t('peers.save')}
            busyLabel={pc === null ? t('pcLink.adding') : t('pcLink.saving')}
            onClick={() => void save()}
          />
        </>
      }
    >
      {pc === null ? (
        <>
          <p>{t('phone.idHint')}</p>
          <TextArea
            ref={idField}
            testId="phone-pc-id"
            label={t('pcLink.id')}
            mono
            spellCheck={false}
            readOnly={wait.waiting}
            value={idText}
            error={idError}
            onChange={typed(text => setIdText(idShown(text)))}
          />
        </>
      ) : (
        <ReadOnlyValue label={t('pcLink.id')} testId="phone-pc-id">
          <Outside mono>{groupId(pc.id)}</Outside>
        </ReadOnlyValue>
      )}
      <TextField
        ref={nameField}
        testId="phone-pc-name"
        label={t('pcLink.name')}
        placeholder={id?.slice(-8)}
        readOnly={wait.waiting}
        value={nameText}
        error={tooLong && t('phone.nameTooLong', { max: String(MAX_NAME_CHARS) })}
        onChange={typed(setNameText)}
      />
      <TextField
        testId="phone-pc-address"
        label={t('pcLink.addressOptional')}
        help={t('pcLink.addressHelp')}
        placeholder="192.168.0.7:47120"
        readOnly={wait.waiting}
        value={addressText}
        onChange={typed(setAddressText)}
      />
      {pc === null && <p>{t('phone.methodsNote')}</p>}
      <NoticeLine notice={notice} />
    </Dialog>
  )
}

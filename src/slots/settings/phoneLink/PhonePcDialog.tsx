// The phone's PC: adding it, or changing its name and address. ★How a phone comes to be let in is not here★: it is asked for by connecting, the band shows
//   how that stands, and the PC decides (ADR-0552).
// ★Another ID is another PC★, so it cannot be changed here: that is Remove and Add.
// The shell checks every value (`read_pc` in `mobile/link/mod.rs`); what a person gets wrong is said here first, at its field (`linkValues.ts`). Any other
//   refusal is the app's sentence (ADR-0607). It has changed nothing: the fields stay, and the way out still says Cancel.
// It waits like a daemon's (`useDialogSubmit.ts`), though a change is only a file to write: it waits for the old link's end.

import { useEffect, useRef, useState } from 'react'

import type { PhoneLinkPc } from '../../../../src-tauri/bindings/PhoneLinkPc'
import { runAsHuman } from '../../../commands/registry'
import { Button } from '../../../components/ui/Button'
import { Dialog } from '../../../components/ui/Dialog'
import { ReadOnlyValue, TextArea, TextField } from '../../../components/ui/Field'
import { SendButton } from '../../../components/ui/SendButton'
import { t } from '../../../i18n'
import { useLanguage } from '../../../i18n/react'
import { parsePeerId } from '../pcLink/AddPcDialog'
import { badValue, groupId, NoticeLine, Outside, peerCall, refusedAt, Sentence } from '../pcLink/peerUi'
import { useDialogSubmit } from '../pcLink/useDialogSubmit'
import { isSocketAddress } from './linkValues'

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
  const idField = useRef<HTMLTextAreaElement>(null)
  const nameField = useRef<HTMLInputElement>(null)
  useEffect(() => (pc === null ? idField.current : nameField.current)?.focus(), []) // eslint-disable-line react-hooks/exhaustive-deps

  const id = pc?.id ?? parsePeerId(idText)
  const idError = pc !== null || idText.trim() === '' ? null : id === null ? t('pcLink.badId') : id === ownId ? t('phone.ownId') : null
  const name = nameText.trim()
  const tooLong = [...name].length > MAX_NAME_CHARS
  const unchanged = pc !== null && name === pc.name && addressText.trim() === (pc.address ?? '')

  const save = useDialogSubmit({
    send:
      id === null || idError !== null || tooLong || unchanged
        ? null
        : () => {
            // An empty name is the ID end, as on the PC.
            const args = { id, name: name === '' ? id.slice(-8) : name, address: addressText }
            return peerCall(pc === null ? 'add' : 'phonePcEdit', async () => {
              const address = addressText.trim()
              if (address !== '' && !isSocketAddress(address)) throw badValue('address')
              return runAsHuman('phoneLink.setPc', args)
            })
          },
    onClose,
  })
  const refused = refusedAt(save.notice)
  const refusedAddress = refused?.field === 'address' ? refused.words : null

  const typed = (set: (text: string) => void) => (e: { target: { value: string } }) => {
    set(e.target.value)
    save.clearNotice()
  }
  return (
    <Dialog
      testId="phone-pc-overlay"
      title={pc === null ? t('pcLink.addPc') : <Sentence text={t('pcLink.editTitle', { name: '{name}' })} values={{ name: pc.name }} />}
      maxWidth={440}
      {...save.dialog}
      actions={
        <>
          <Button testId="phone-pc-close" onClick={onClose}>
            {t('peers.cancel')}
          </Button>
          <SendButton
            {...save.button}
            kind="main"
            testId="phone-pc-save"
            label={pc === null ? t('pcLink.add') : t('peers.save')}
            busyLabel={pc === null ? t('pcLink.adding') : t('pcLink.saving')}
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
            readOnly={save.waiting}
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
        readOnly={save.waiting}
        value={nameText}
        error={tooLong && t('phone.nameTooLong', { max: String(MAX_NAME_CHARS) })}
        onChange={typed(setNameText)}
      />
      <TextField
        testId="phone-pc-address"
        label={t('pcLink.addressOptional')}
        help={refusedAddress === null && t('phone.addressHelp')}
        error={refusedAddress}
        placeholder="192.168.0.7:47120"
        readOnly={save.waiting}
        value={addressText}
        onChange={typed(setAddressText)}
      />
      {pc === null && <p>{t('phone.methodsNote')}</p>}
      <NoticeLine notice={refusedAddress === null ? save.notice : undefined} />
    </Dialog>
  )
}

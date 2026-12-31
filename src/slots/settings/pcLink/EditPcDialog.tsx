// ADR-0463: the edit dialog of one listed PC (PRD R6a) — its name, its direct address, its ID and, while it is linked, how the link runs (both
//   read-only); [Cancel] and [Save] at the right. Removing a PC is its row's Remove… (`PcConnectionTab.tsx`), never this dialog's — one
//   dialog at a time (ADR-0518 d2).
// ★It says the PC's state and the daemon's warning about it whole★: in the row the warning has only what is left of one line (ui-rules R56). Neither says
//   one while no PC can link (`warningAbout`).
// ★The address field is always there★ (ui-rules R37): unavailable, with the reason, while External direct is off, unless an address is saved: that one can
//   still be changed or cleared (ADR-0600 decision 6). The address the link runs on
//   shows under it, said to be found automatically unless it is the one typed in. ★The route is what the daemon says now★ (R36): a link can start
//   over the relay and turn direct while the dialog is open; nothing said = nothing shown.
// ★[Save] sends only the values on screen, and only those that differ★ (`peers.rename`, then `peers.setAddress` — an empty address
//   clears it), as one send (`useDialogSubmit.ts`) across both, each with its own deadline; the fields are read-only meanwhile.
//   ★A typed value is a draft only while its word differs from the saved value★ (ADR-0512's card rule, PRD O15): it ends when the
//   saved value comes to equal it, and typed back to the saved value it is no draft (shown only while focused); a saved value changed
//   elsewhere to something else keeps a pending draft on screen and pending — [Save] then sends it over that value. ★After a refusal★ the dialog reads the
//   list (`peerStore.read`): its own answer brings the saved values, so a field that landed is no longer pending and [Save] then sends
//   only the rest; a read that failed or was overtaken says the state may be out of date. Nothing here turns exposure on.
// ★A name the daemon's name rule refuses (`pcName.ts`) is never sent★: its line shows under the field and [Save] stays off; a name the
//   daemon still refuses shows its refusal.
// A PC removed while the dialog is open → it says so and offers only [Close].
// ADR-0394

import { useEffect, useRef, useState } from 'react'

import type { PeerState } from '../../../../crates/engram-dashboard-protocol/bindings/PeerState'
import { runAsHuman } from '../../../commands/registry'
import { Button } from '../../../components/ui/Button'
import { Dialog } from '../../../components/ui/Dialog'
import { ReadOnlyValue, TextField } from '../../../components/ui/Field'
import { SendButton } from '../../../components/ui/SendButton'
import { t } from '../../../i18n'
import { usePeerStore } from '../../../store/peerStore'
import { pcNameError } from './pcName'
import { DialogLine, groupId, Outside, peerCall, refusedAt, Sentence, warningAbout, type Notice } from './peerUi'
import { PcState } from './rowParts'
import { useDialogSubmit } from './useDialogSubmit'

/**
 * A field's value: what the person typed, else the saved value (`null` = the PC is gone). Typed text whose word equals the saved
 * value is no draft — only shown while the field has the focus (`blur` drops it; `set` does not trim, so a space just typed stays
 * on screen). A saved value that changes ends a draft equal to the new value or to the one before it (not pending then); a
 * pending draft stays over a different value (head).
 */
function useDraft(saved: string | null) {
  const [draft, setDraft] = useState<string | null>(null)
  const before = useRef(saved)
  useEffect(() => {
    const was = before.current
    before.current = saved
    if (draft === null || saved === null) return
    const word = draft.trim()
    if (word === saved || word === was) setDraft(null)
  }, [saved]) // eslint-disable-line react-hooks/exhaustive-deps
  return {
    text: draft ?? saved ?? '',
    set: (text: string) => {
      if (saved !== null) setDraft(text)
    },
    blur: () => {
      if (draft !== null && saved !== null && draft.trim() === saved) setDraft(null)
    },
    /** The trimmed value on screen while it differs from the saved one. */
    pending: (): string | undefined => {
      if (draft === null || saved === null) return undefined
      const value = draft.trim()
      return value !== saved ? value : undefined
    },
  }
}

export function EditPcDialog({ id, state, onClose }: { id: string; state: PeerState; onClose: () => void }) {
  const pc = state.pcs.find(p => p.id === id) ?? null
  // The name the title keeps once the PC is gone.
  const lastName = useRef(pc?.name ?? '')
  if (pc !== null) lastName.current = pc.name
  const direct = state.network?.direct === true
  const warning = pc === null ? null : warningAbout(pc, state)
  const name = useDraft(pc?.name ?? null)
  const savedAddress = pc?.address ?? ''
  const address = useDraft(pc === null ? null : savedAddress)
  // By the saved address, not the text: the field must not turn off under the last character deleted.
  const addressUsable = direct || savedAddress !== ''
  const [readFailed, setReadFailed] = useState(false)
  const nameField = useRef<HTMLInputElement>(null)
  const modalBox = useRef<HTMLDivElement>(null)
  const closeButton = useRef<HTMLButtonElement>(null)

  useEffect(() => nameField.current?.focus(), [])

  const gone = pc === null
  // A PC gone takes [Save] away: when the focus went with it, it goes to [Close] — never to the body, where Esc would miss the dialog. The focus on the
  //   dialog box itself (a press on its text) stays. While a modal above (main's approval popup) makes this dialog inert it cannot take
  //   the focus; it is placed when this dialog is on top again.
  const lead = () => {
    const el = modalBox.current
    if (el === null || el.contains(document.activeElement) || el.closest('[inert]') !== null) return
    if (gone) closeButton.current?.focus()
    else nameField.current?.focus()
  }
  useEffect(lead, [gone]) // eslint-disable-line react-hooks/exhaustive-deps
  const newName = name.pending()
  const newAddress = addressUsable ? address.pending() : undefined
  const nameError = newName !== undefined ? pcNameError(newName) : null
  const canSave =
    !gone && (newName !== undefined || newAddress !== undefined) && name.text.trim() !== '' && nameError === null

  const inUse = pc?.route === 'direct' ? (pc.address_in_use ?? null) : null

  const send = async () => {
    setReadFailed(false)
    // ADR-0519: an address refused after the rename landed says the name was saved.
    let renamed = false
    if (newName !== undefined) {
      await peerCall('rename', () => runAsHuman('peers.rename', { id, name: newName }))
      renamed = true
    }
    if (newAddress !== undefined) {
      const op = renamed ? 'setAddressAfterRename' : 'setAddress'
      await peerCall(op, () => runAsHuman('peers.setAddress', { id, address: newAddress }))
    }
  }
  const save = useDialogSubmit({
    send: canSave ? send : null,
    onClose,
    // The rebase (head): the group stays locked while the list is read, so [Save] sends what is pending after it.
    onRefused: async wait => {
      const read = await wait.run(() => usePeerStore.getState().read(), 'rebase')
      if ('ok' in read && 'failed' in read.ok) setReadFailed(true)
    },
  })

  const refused = refusedAt(save.notice)
  const refusedName = refused?.field === 'name' ? refused.words : null
  const refusedAddress = refused?.field === 'address' ? refused.words : null
  // ADR-0519: what an address refused after the rename does not say by itself is that the name was saved.
  const renamed = save.notice?.kind === 'failed' && save.notice.refusal.tag === 'setAddressAfterRename'
  const line: Notice | undefined =
    refusedName === null && refusedAddress === null ? save.notice : renamed ? { kind: 'line', key: 'pcLink.refusedSetAddressAfterRename' } : undefined

  return (
    <Dialog
      testId="pc-edit-overlay"
      title={<Sentence text={t('pcLink.editTitle', { name: '{name}' })} values={{ name: lastName.current }} />}
      maxWidth={440}
      boxRef={modalBox}
      onTopAgain={lead}
      {...save.dialog}
      actions={
        <>
          <Button ref={closeButton} testId="pc-edit-close" onClick={onClose}>
            {gone || save.sent ? t('pcLink.close') : t('peers.cancel')}
          </Button>
          {!gone && <SendButton {...save.button} kind="main" testId="pc-edit-save" label={t('peers.save')} busyLabel={t('pcLink.saving')} />}
        </>
      }
    >
      {/* The space a field has above it further down: here there is no line between the title and it. */}
      <div className="pt-2.5">
        <TextField
          ref={nameField}
          testId="pc-edit-name"
          label={t('pcLink.name')}
          help={refusedName === null && <Sentence text={t('pcLink.nameHelp', { name: '{name}' })} values={{ name: name.text.trim() }} />}
          error={!gone && (nameError !== null ? t(nameError) : refusedName)}
          readOnly={gone || save.waiting}
          value={name.text}
          onBlur={name.blur}
          onChange={e => {
            name.set(e.target.value)
            save.clearNotice()
          }}
        />
      </div>
      <TextField
        testId="pc-edit-address"
        label={t('pcLink.addressOptional')}
        help={
          <>
            {refusedAddress === null && <div>{direct ? t('pcLink.addressHelp') : t('pcLink.addressOff')}</div>}
            {inUse !== null && (
              <div data-testid="pc-edit-address-in-use">
                <Sentence
                  text={inUse === pc?.address ? t('pcLink.addressInUse', { address: '{address}' }) : t('pcLink.addressFound', { address: '{address}' })}
                  values={{ address: inUse }}
                />
              </div>
            )}
          </>
        }
        error={refusedAddress}
        disabled={!addressUsable}
        readOnly={gone || save.waiting}
        value={address.text}
        onBlur={address.blur}
        onChange={e => {
          address.set(e.target.value)
          save.clearNotice()
        }}
      />
      <ReadOnlyValue label={t('pcLink.id')} testId="pc-edit-id">
        <Outside mono>{groupId(id)}</Outside>
      </ReadOnlyValue>
      {pc !== null && (
        <ReadOnlyValue label={t('pcLink.pcState')} testId="pc-edit-state">
          <PcState pc={pc} />
          {warning !== null && (
            <div>
              <Outside>{warning}</Outside>
            </div>
          )}
        </ReadOnlyValue>
      )}
      {(pc?.route === 'direct' || pc?.route === 'relay') && (
        <ReadOnlyValue label={t('pcLink.route')} testId="pc-edit-route">
          {pc.route === 'direct' ? t('pcLink.routeDirect') : t('pcLink.routeRelay')}
        </ReadOnlyValue>
      )}
      {gone && (
        <p role="alert" data-testid="pc-edit-gone">
          {t('pcLink.alreadyRemoved')}
        </p>
      )}
      <DialogLine notice={line} />
      {readFailed && (
        <p role="status" data-testid="pc-edit-read-failed">
          {t('pcLink.readFailedStale')}
        </p>
      )}
    </Dialog>
  )
}

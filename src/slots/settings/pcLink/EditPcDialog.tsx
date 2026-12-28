// ADR-0463: the edit dialog of one listed PC (PRD R6a) — its name, its direct address, its ID and, while it is linked, how the link runs (both
//   read-only); [Cancel] and [Save] at the right. Removing a PC is its row's Remove… (`PcConnectionTab.tsx`), never this dialog's — one
//   dialog at a time (ADR-0518 d2).
// ★The address field is always there★ (ui-rules R37): unavailable, with the reason, while External direct is off. The address the link runs on
//   shows under it, said to be found automatically unless it is the one typed in. ★The route is what the daemon says now★ (R36): a link can start
//   over the relay and turn direct while the dialog is open; nothing said = nothing shown.
// ★[Save] sends only the values on screen, and only those that differ★ (`peers.rename`, then `peers.setAddress` — an empty address
//   clears it), as one lock group (`useDaemonWait`) across both, each with its own deadline; the fields are read-only meanwhile.
//   ★A typed value is a draft only while its word differs from the saved value★ (ADR-0512's card rule, PRD O15): it ends when the
//   saved value comes to equal it, and typed back to the saved value it is no draft (shown only while focused); a saved value changed
//   elsewhere to something else keeps a pending draft on screen and pending — [Save] then sends it over that value. ★After a refusal★ the dialog reads the
//   list (`peerStore.read`): its own answer brings the saved values, so a field that landed is no longer pending and [Save] then sends
//   only the rest; a read that failed or was overtaken says the state may be out of date. ★After no answer★ it infers nothing: the
//   line says the change may or may not have been made, the fields stay and both buttons are on again. Nothing here turns
//   exposure on.
// ★A name the daemon's name rule refuses (`pcName.ts`) is never sent★: its line shows under the field and [Save] stays off; a name the
//   daemon still refuses shows its refusal.
// A PC removed while the dialog is open → it says so and offers only [Close].
// ★While [Save] waits, Esc does nothing★; the way out says Close, as after a [Save] that did not land whole — it takes nothing back (what
//   landed stays, the outcome is then only logged — `daemonWait.tsx`). A
//   press on the backdrop never closes it (`Modal`).
// ADR-0394

import { useEffect, useRef, useState } from 'react'

import type { PeerState } from '../../../../crates/engram-dashboard-protocol/bindings/PeerState'
import { runAsHuman } from '../../../commands/registry'
import { Button } from '../../../components/ui/Button'
import { useDaemonWait } from '../../../components/ui/daemonWait'
import { Dialog } from '../../../components/ui/Dialog'
import { TextField } from '../../../components/ui/Field'
import { t } from '../../../i18n'
import { usePeerStore } from '../../../store/peerStore'
import { ReadOnlyValue } from './dialogParts'
import { pcNameError } from './pcName'
import { groupId, NoticeLine, Outside, peerCall, SendButton, Sentence, type Notice } from './peerUi'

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
  const name = useDraft(pc?.name ?? null)
  const address = useDraft(pc === null ? null : (pc.address ?? ''))
  const wait = useDaemonWait()
  const [refusal, setRefusal] = useState<Notice | undefined>(undefined)
  const [readFailed, setReadFailed] = useState(false)
  const mounted = useRef(false)
  const nameField = useRef<HTMLInputElement>(null)
  const modalBox = useRef<HTMLDivElement>(null)
  const closeButton = useRef<HTMLButtonElement>(null)

  useEffect(() => {
    mounted.current = true
    nameField.current?.focus()
    return () => {
      mounted.current = false
    }
  }, [])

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
  const newAddress = direct ? address.pending() : undefined
  const nameError = newName !== undefined ? pcNameError(newName) : null
  const canSave =
    !wait.waiting && !gone && (newName !== undefined || newAddress !== undefined) && name.text.trim() !== '' && nameError === null

  // A [Save] was sent: what it changed is not taken back by leaving.
  const [sent, setSent] = useState(false)
  const inUse = pc?.route === 'direct' ? (pc.address_in_use ?? null) : null

  const save = async () => {
    const result = await wait.run(
      async () => {
        setRefusal(undefined)
        setReadFailed(false)
        setSent(true)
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
      },
      'save',
      { noAnswerLabel: 'pcLink.noAnswerChange' },
    )
    if ('busy' in result || !mounted.current) return
    if ('ok' in result) {
      onClose()
    } else if ('noAnswer' in result) {
      setRefusal({ kind: 'line', key: 'pcLink.noAnswerChange' })
    } else {
      setRefusal(result.failed)
      // The rebase (head): the group stays locked while the list is read, so [Save] sends what is pending after it.
      const read = await wait.run(() => usePeerStore.getState().read(), 'rebase')
      if (mounted.current && 'ok' in read && 'failed' in read.ok) setReadFailed(true)
    }
  }

  return (
    <Dialog
      testId="pc-edit-overlay"
      title={<Sentence text={t('pcLink.editTitle', { name: '{name}' })} values={{ name: lastName.current }} />}
      maxWidth={440}
      boxRef={modalBox}
      onTopAgain={lead}
      onEscape={() => {
        if (!wait.waiting) onClose()
      }}
      onBack={wait.waiting ? 'must-answer' : onClose}
      actions={
        <>
          <Button ref={closeButton} testId="pc-edit-close" onClick={onClose}>
            {gone || sent ? t('pcLink.close') : t('peers.cancel')}
          </Button>
          {!gone && (
            <SendButton
              kind="main"
              testId="pc-edit-save"
              wait={wait}
              tag="save"
              disabled={!canSave}
              label={t('peers.save')}
              busyLabel={t('pcLink.saving')}
              onClick={() => void save()}
            />
          )}
        </>
      }
    >
      {/* The space a field has above it further down: here there is no line between the title and it. */}
      <div className="pt-2.5">
        <TextField
          ref={nameField}
          testId="pc-edit-name"
          label={t('pcLink.name')}
          help={<Sentence text={t('pcLink.nameHelp', { name: '{name}' })} values={{ name: name.text.trim() }} />}
          error={!gone && nameError !== null && t(nameError)}
          readOnly={gone || wait.waiting}
          value={name.text}
          onBlur={name.blur}
          onChange={e => {
            name.set(e.target.value)
            setRefusal(undefined)
          }}
        />
      </div>
      <TextField
        testId="pc-edit-address"
        label={t('pcLink.addressOptional')}
        help={
          <>
            <div>{direct ? t('pcLink.addressHelp') : t('pcLink.addressOff')}</div>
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
        disabled={!direct}
        readOnly={gone || wait.waiting}
        value={address.text}
        onBlur={address.blur}
        onChange={e => {
          address.set(e.target.value)
          setRefusal(undefined)
        }}
      />
      <ReadOnlyValue label={t('pcLink.id')} testId="pc-edit-id">
        <Outside mono>{groupId(id)}</Outside>
      </ReadOnlyValue>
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
      <NoticeLine notice={refusal} />
      {readFailed && (
        <p role="status" data-testid="pc-edit-read-failed">
          {t('pcLink.readFailedStale')}
        </p>
      )}
    </Dialog>
  )
}

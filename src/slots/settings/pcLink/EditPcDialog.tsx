// ADR-0463: the edit dialog of one listed PC (PRD R6a) — its ID (read-only), its name and, while External direct is on, its direct
//   address; [Remove] at the bottom left, [Close] and [Save] at the right.
// ★[Save] sends only the values on screen, and only those that differ★ (`peers.rename`, `peers.setAddress` — an empty address clears it).
//   A typed value remembers the saved value it was typed over and goes when that saved value moves (changed elsewhere), so the field
//   shows the new one — no silent revert by a later Save (the tab's draft rule). A refusal shows in the dialog (failure rule a) and
//   keeps it open; nothing here turns exposure on.
// ★[Remove] asks first★ (the shared `ConfirmDialog`: Cancel is the default answer, the confirm button waits out the hold); only its
//   [Remove] removes. Removed for this run but not saved → the dialog stays with the restart warning and [Close]. A PC removed
//   elsewhere while the dialog is open → it says so and offers only [Close]; an open confirm goes with it and does not come back if
//   the same ID is listed again — `peers.remove` names only the ID, so a stale confirm would remove whatever entry is listed then.
// ★While [Save] or [Remove] is on its way the dialog cannot be dismissed★ (Esc, the backdrop and [Close] wait) — its outcome, a refusal
//   or the restart warning, must reach the person.
// ADR-0394

import { useEffect, useId, useRef, useState } from 'react'

import type { PeerState } from '../../../../crates/engram-dashboard-protocol/bindings/PeerState'
import { runAsHuman } from '../../../commands/registry'
import { t } from '../../../i18n'
import { ConfirmDialog } from '../../../components/ui/ConfirmDialog'
import { Modal } from '../../../components/ui/Modal'
import { DialogField, PlainButton } from './dialogParts'
import { Btn, groupId, input, muted, NoticeLine, Outside, Sentence, type Notice } from './peerUi'

/** What a person typed in a field, and the saved value it was typed over. */
type Draft = { text: string; base: string }

/** A field's value: its draft while one is typed over the current saved value, else the saved value (`null` = the PC is gone). */
function useDraft(saved: string | null) {
  const [draft, setDraft] = useState<Draft | null>(null)
  useEffect(() => {
    if (draft !== null && draft.base !== saved) setDraft(null)
  }, [saved]) // eslint-disable-line react-hooks/exhaustive-deps
  return {
    text: draft?.text ?? saved ?? '',
    set: (text: string) => {
      if (saved !== null) setDraft(d => ({ text, base: d?.base ?? saved }))
    },
    /** The trimmed value on screen while it differs from the saved one. */
    pending: (): string | undefined => {
      if (draft === null || saved === null) return undefined
      const value = draft.text.trim()
      return value !== saved ? value : undefined
    },
  }
}

function failed(e: unknown): Notice {
  return { kind: 'failed', message: e instanceof Error ? e.message : String(e) }
}

export function EditPcDialog({ id, state, onClose }: { id: string; state: PeerState; onClose: () => void }) {
  const pc = state.pcs.find(p => p.id === id) ?? null
  // The name the title keeps once the PC is gone.
  const lastName = useRef(pc?.name ?? '')
  if (pc !== null) lastName.current = pc.name
  const direct = state.network?.direct === true
  const name = useDraft(pc?.name ?? null)
  const address = useDraft(pc === null ? null : (pc.address ?? ''))
  const [busy, setBusy] = useState(false)
  const [refusal, setRefusal] = useState<Notice | undefined>(undefined)
  const [confirming, setConfirming] = useState(false)
  const [removedNotSaved, setRemovedNotSaved] = useState(false)
  const nameField = useRef<HTMLInputElement>(null)
  const removeButton = useRef<HTMLDivElement>(null)
  const box = useRef<HTMLDivElement>(null)
  const closeButton = useRef<HTMLButtonElement>(null)
  const wasConfirming = useRef(false)
  const titleId = useId()
  const nameInput = useId()
  const addressInput = useId()

  useEffect(() => {
    nameField.current?.focus()
  }, [])
  // Back to [Remove] once the confirm is gone and this dialog is no longer inert.
  useEffect(() => {
    if (wasConfirming.current && !confirming) removeButton.current?.querySelector<HTMLElement>('button')?.focus()
    wasConfirming.current = confirming
  }, [confirming])

  // Gone = removed elsewhere; the dialog's own removal shows its own outcome.
  const gone = pc === null && !busy && !removedNotSaved
  const ended = gone || removedNotSaved
  // Ending takes [Save] and [Remove] away, and a push turning External direct off takes the address field away: when the focus went
  //   with them, it goes to [Close] once ended, else to the name field — never to the body, where Esc would miss the dialog. While a
  //   modal above makes this dialog inert it cannot take the focus; it is placed when this dialog is on top again.
  const lead = () => {
    const el = box.current
    if (el === null || el.contains(document.activeElement) || el.closest('[inert]') !== null) return
    if (ended) closeButton.current?.focus()
    else nameField.current?.focus()
  }
  useEffect(lead, [ended, direct]) // eslint-disable-line react-hooks/exhaustive-deps
  // The confirm goes when the PC does (head).
  useEffect(() => {
    if (ended) setConfirming(false)
  }, [ended])
  const newName = name.pending()
  const newAddress = direct ? address.pending() : undefined
  const canSave = !busy && !ended && (newName !== undefined || newAddress !== undefined) && name.text.trim() !== ''

  const save = async () => {
    setBusy(true)
    setRefusal(undefined)
    try {
      if (newName !== undefined) await runAsHuman('peers.rename', { id, name: newName })
      if (newAddress !== undefined) await runAsHuman('peers.setAddress', { id, address: newAddress })
    } catch (e) {
      setRefusal(failed(e))
      setBusy(false)
      return
    }
    onClose()
  }

  const remove = async () => {
    setBusy(true)
    setRefusal(undefined)
    try {
      const answer = await runAsHuman('peers.remove', { id })
      if ((answer as { saved?: unknown } | null)?.saved !== false) {
        onClose()
        return
      }
      setRemovedNotSaved(true)
    } catch (e) {
      setRefusal(failed(e))
    }
    setBusy(false)
  }

  return (
    <>
      <Modal
        testId="pc-edit-overlay"
        labelledBy={titleId}
        maxWidth={460}
        fill
        onBackdrop={busy ? undefined : onClose}
        onTopAgain={lead}
        onKeyDown={e => {
          if (e.key === 'Escape') {
            e.preventDefault()
            e.stopPropagation()
            if (!busy) onClose()
          }
        }}
      >
        <div ref={box} data-testid="pc-edit-dialog">
          <h2 id={titleId} style={{ fontSize: 13, margin: '0 0 8px' }}>
            <Sentence text={t('pcLink.editTitle', { name: '{name}' })} values={{ name: lastName.current }} />
          </h2>
          <div style={{ margin: '0 0 8px' }}>
            <div style={muted}>{t('pcLink.id')}</div>
            <div data-testid="pc-edit-id">
              <Outside mono>{groupId(id)}</Outside>
            </div>
          </div>
          <DialogField label={t('pcLink.name')} inputId={nameInput}>
            <input
              ref={nameField}
              id={nameInput}
              data-testid="pc-edit-name"
              readOnly={ended}
              style={input}
              value={name.text}
              onChange={e => {
                name.set(e.target.value)
                setRefusal(undefined)
              }}
            />
          </DialogField>
          {direct && (
            <DialogField label={t('peers.address')} inputId={addressInput}>
              <input
                id={addressInput}
                data-testid="pc-edit-address"
                readOnly={ended}
                style={input}
                value={address.text}
                onChange={e => {
                  address.set(e.target.value)
                  setRefusal(undefined)
                }}
              />
            </DialogField>
          )}
          {gone && (
            <div role="alert" data-testid="pc-edit-gone" style={{ margin: '0 0 8px' }}>
              {t('pcLink.alreadyRemoved')}
            </div>
          )}
          {removedNotSaved && (
            <div role="alert" data-testid="pc-edit-not-saved" style={{ margin: '0 0 8px' }}>
              {t('pcLink.removeNotSaved')}
            </div>
          )}
          <NoticeLine notice={refusal} />
          <div style={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: 6, marginTop: 8 }}>
            {!ended && (
              <div ref={removeButton}>
                <Btn testId="pc-edit-remove" off={busy} onClick={() => setConfirming(true)}>
                  <span style={{ color: 'var(--status-danger)' }}>{t('peers.remove')}</span>
                </Btn>
              </div>
            )}
            <span style={{ flex: 1 }} />
            <PlainButton buttonRef={closeButton} testId="pc-edit-close" off={busy} onClick={onClose}>
              {t('pcLink.close')}
            </PlainButton>
            {!ended && (
              <Btn testId="pc-edit-save" off={!canSave} onClick={() => void save()}>
                {t('peers.save')}
              </Btn>
            )}
          </div>
        </div>
      </Modal>
      {confirming && !ended && (
        <ConfirmDialog
          testId="pc-remove"
          title={<Sentence text={t('pcLink.removeTitle', { name: '{name}' })} values={{ name: lastName.current }} />}
          confirmLabel={t('peers.remove')}
          danger
          hold
          onAnswer={answer => {
            setConfirming(false)
            if (answer === 'confirm') void remove()
          }}
        />
      )}
    </>
  )
}

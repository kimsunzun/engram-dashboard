// ADR-0463: the edit dialog of one listed PC (PRD R6a) — its ID (read-only), its name and, while External direct is on, its direct
//   address; [Remove] at the bottom left, [Close] and [Save] at the right.
// ★[Save] sends only the values on screen, and only those that differ★ (`peers.rename`, then `peers.setAddress` — an empty address
//   clears it), as one lock group (`useDaemonWait`) across both, each with its own deadline; the fields are read-only meanwhile.
//   ★A typed value is a draft only while its word differs from the saved value★ (ADR-0512's card rule, PRD O15): it ends when the
//   saved value comes to equal it, and typed back to the saved value it is no draft (shown only while focused); a saved value changed
//   elsewhere to something else keeps a pending draft on screen and pending — [Save] then sends it over that value. ★After a refusal★ the dialog reads the
//   list (`peerStore.read`): its own answer brings the saved values, so a field that landed is no longer pending and [Save] then sends
//   only the rest; a read that failed or was overtaken says the state may be out of date. ★After no answer★ it infers nothing: the
//   line says the change may or may not have been made, the fields stay and [Save] and [Close] are on again. Nothing here turns
//   exposure on.
// ★[Remove] asks first★ (`ConfirmDialog`: Cancel is the default answer, Enter cancels, the confirm button waits out the hold); only its
//   [Remove] removes. ★The panel's per-row guard owns the Remove★ (`PcRemovals`, held by `PcConnectionTab.tsx`), so it outlives this
//   dialog: while it waits, the [Remove] of any Edit dialog for that PC is off. Its outcome goes to the Edit dialog open for that PC —
//   this one or one reopened meanwhile: a refusal or no answer shows here; removed (saved or not) or no longer listed closes it, the
//   warnings going to the Other PCs section. The dialog never says "already removed" for its own removal. The confirm stays while the
//   Remove waits and goes on every outcome.
// ★Decision pending (PRD O12 narrowing)★: after no answer the dialog that sent the Remove offers only [Close] — a resent remove could
//   remove a PC added again since; to remove again the person reopens Edit on the current row.
// A PC removed elsewhere while the dialog is open → it says so and offers only [Close]; an open confirm goes with it and does not come
//   back if the same ID is listed again — `peers.remove` names only the ID, so a stale confirm would remove whatever entry is listed then.
// ★While [Save] or a Remove of this PC waits, Esc and the backdrop do nothing★; [Close] closes (what landed stays, the outcome is then
//   only logged — `daemonWait.tsx`, or shown in the Other PCs section for a Remove).
// ADR-0394

import { createContext, useContext, useEffect, useId, useRef, useState } from 'react'

import type { PeerState } from '../../../../crates/engram-dashboard-protocol/bindings/PeerState'
import { runAsHuman } from '../../../commands/registry'
import { useDaemonWait, WaitLabel, type DaemonWait } from '../../../components/ui/daemonWait'
import { t } from '../../../i18n'
import { Modal } from '../../../components/ui/Modal'
import { usePeerStore } from '../../../store/peerStore'
import { ConfirmDialog, DialogField, PlainButton } from './ConfirmDialog'
import { Btn, groupId, input, muted, NoticeLine, Outside, Sentence, type Notice } from './peerUi'

/** What a Remove of one PC came to, as the Edit dialog open for that PC is told. */
export type RemoveOutcome =
  /** Removed (saved or not) or no longer listed: the dialog closes — a warning shows in the Other PCs section. */
  | { close: true }
  /** Refused, or no answer in time: shown in the dialog. */
  | { notice: Notice; noAnswer: boolean }

/** The panel's Remove guard of one PC. */
export interface RemoveGuard {
  /** Its lock group — waiting while a Remove of that PC is on its way, whichever dialog sent it. */
  wait: DaemonWait
  /** Sends `peers.remove --id` on it; nothing while it waits. */
  remove(): void
}

/** The panel's Remove guards, as an Edit dialog reaches them. */
export interface PcRemovals {
  /** The guard of a listed PC, or of one whose Remove still waits — `undefined` until the panel has placed it. */
  guardOf(id: string): RemoveGuard | undefined
  /** Makes `show` the receiver of that PC's Remove outcomes until the returned call — the Edit dialog open for that PC. */
  listen(id: string, show: (outcome: RemoveOutcome) => void): () => void
}

/** Provided by the panel that renders the edit dialog (`PcConnectionTab.tsx` `RemoveGuards`). */
export const PcRemovalContext = createContext<PcRemovals | null>(null)

/**
 * A field's value: what the person typed, else the saved value (`null` = the PC is gone). Typed text whose word equals the saved
 * value is no draft — only shown while the field has the focus (`blur` drops it; `set` does not trim, so a space typed on the way to
 * "office 2" stays). A saved value that changes ends a draft equal to the new value or to the one before it (not pending then); a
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
  const removals = useContext(PcRemovalContext)
  if (removals === null) throw new Error('EditPcDialog needs the PcRemovalContext of the panel that renders it')
  const guard = removals.guardOf(id)
  const removing = guard?.wait.waiting === true
  const pc = state.pcs.find(p => p.id === id) ?? null
  // The name the title keeps once the PC is gone.
  const lastName = useRef(pc?.name ?? '')
  if (pc !== null) lastName.current = pc.name
  const direct = state.network?.direct === true
  const name = useDraft(pc?.name ?? null)
  const address = useDraft(pc === null ? null : (pc.address ?? ''))
  // [Save]'s lock group; the Remove's is the guard's.
  const wait = useDaemonWait()
  const [refusal, setRefusal] = useState<Notice | undefined>(undefined)
  const [readFailed, setReadFailed] = useState(false)
  const [confirming, setConfirming] = useState(false)
  // A Remove of this PC got no answer here (sent here, or waited on while it was open) — its absence from the list may be that Remove,
  //   not "removed elsewhere". A refusal removed nothing, so it does not count.
  const [ownRemoval, setOwnRemoval] = useState(false)
  // This dialog sent the Remove and it got no answer: only [Close] (head — decision pending).
  const [unanswered, setUnanswered] = useState(false)
  const sentRemove = useRef(false)
  const mounted = useRef(false)
  const nameField = useRef<HTMLInputElement>(null)
  const removeButton = useRef<HTMLDivElement>(null)
  const modalBox = useRef<HTMLDivElement>(null)
  const closeButton = useRef<HTMLButtonElement>(null)
  const wasConfirming = useRef(false)
  const titleId = useId()
  const nameInput = useId()
  const addressInput = useId()

  useEffect(() => {
    mounted.current = true
    nameField.current?.focus()
    return () => {
      mounted.current = false
    }
  }, [])
  // Back to [Remove] once the confirm is gone and this dialog is no longer inert.
  useEffect(() => {
    if (wasConfirming.current && !confirming) removeButton.current?.querySelector<HTMLElement>('button')?.focus()
    wasConfirming.current = confirming
  }, [confirming])
  const onRemoved = useRef<(outcome: RemoveOutcome) => void>(() => {})
  onRemoved.current = outcome => {
    setConfirming(false)
    if ('close' in outcome) {
      onClose()
      return
    }
    if (outcome.noAnswer) setOwnRemoval(true)
    setRefusal(outcome.notice)
    if (outcome.noAnswer && sentRemove.current) setUnanswered(true)
  }
  const { listen } = removals
  useEffect(() => listen(id, outcome => onRemoved.current(outcome)), [listen, id])

  // Gone = removed elsewhere; a removal of this PC that waits or got no answer here shows its own outcome.
  const gone = pc === null && !removing && !ownRemoval
  const ended = unanswered || (pc === null && !removing)
  // Ending takes [Save] and [Remove] away, and a push turning External direct off takes the address field away: when the focus went
  //   with them, it goes to [Close] once ended, else to the name field — never to the body, where Esc would miss the dialog. The focus on
  //   the dialog box itself (a press on its text) stays. While a modal above makes this dialog inert it cannot take the focus; it is
  //   placed when this dialog is on top again.
  const lead = () => {
    const el = modalBox.current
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
  const canSave = !wait.waiting && !removing && !ended && (newName !== undefined || newAddress !== undefined) && name.text.trim() !== ''

  const save = async () => {
    const result = await wait.run(
      async () => {
        setRefusal(undefined)
        setReadFailed(false)
        if (newName !== undefined) await runAsHuman('peers.rename', { id, name: newName })
        if (newAddress !== undefined) await runAsHuman('peers.setAddress', { id, address: newAddress })
      },
      'save',
      { noAnswerLabel: t('pcLink.noAnswerChange') },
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
    <>
      <Modal
        testId="pc-edit-overlay"
        labelledBy={titleId}
        maxWidth={460}
        fill
        boxRef={modalBox}
        onBackdrop={wait.waiting || removing ? undefined : onClose}
        onTopAgain={lead}
        onKeyDown={e => {
          if (e.key === 'Escape') {
            e.preventDefault()
            e.stopPropagation()
            if (!wait.waiting && !removing) onClose()
          }
        }}
      >
        <div data-testid="pc-edit-dialog">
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
              readOnly={ended || pc === null || wait.waiting}
              style={input}
              value={name.text}
              onBlur={name.blur}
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
                readOnly={ended || pc === null || wait.waiting}
                style={input}
                value={address.text}
                onBlur={address.blur}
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
          <NoticeLine notice={refusal} />
          {readFailed && (
            <div role="status" data-testid="pc-edit-read-failed" style={{ ...muted, marginTop: 4 }}>
              {t('pcLink.readFailedStale')}
            </div>
          )}
          <div style={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: 6, marginTop: 8 }}>
            {!ended && (
              <div ref={removeButton}>
                <Btn testId="pc-edit-remove" off={wait.waiting || removing || guard === undefined} onClick={() => setConfirming(true)}>
                  <span style={{ color: 'var(--status-danger)' }}>{t('peers.remove')}</span>
                </Btn>
              </div>
            )}
            <span style={{ flex: 1 }} />
            <PlainButton buttonRef={closeButton} testId="pc-edit-close" onClick={onClose}>
              {t('pcLink.close')}
            </PlainButton>
            {!ended && (
              <Btn testId="pc-edit-save" off={!canSave} onClick={() => void save()}>
                <WaitLabel wait={wait} tag="save" label={t('peers.save')} busyLabel={t('pcLink.saving')} />
              </Btn>
            )}
          </div>
        </div>
      </Modal>
      {confirming && !ended && guard !== undefined && (
        <ConfirmDialog
          testId="pc-remove"
          title={<Sentence text={t('pcLink.removeTitle', { name: '{name}' })} values={{ name: lastName.current }} />}
          confirmLabel={t('peers.remove')}
          onCancel={() => setConfirming(false)}
          onConfirm={() => {
            sentRemove.current = true
            setRefusal(undefined)
            setReadFailed(false)
            guard.remove()
          }}
          waiting={{ wait: guard.wait, busyLabel: t('pcLink.removing') }}
        />
      )}
    </>
  )
}

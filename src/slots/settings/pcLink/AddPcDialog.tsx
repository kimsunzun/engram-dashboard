// ADR-0463: the add dialog of the PC connection tab (PRD R6) — "Add another PC", a nearby PC's [Add] or a tried-to-connect PC's [Add]
//   open it, empty or prefilled.
// ★Nothing is sent for an ID the dialog can tell is wrong★: the ID is checked in the daemon's `PeerId::parse` forms (spaces dropped,
//   64 hex digits in either case), then against this PC's own ID and the listed PCs. Every other refusal is the daemon's, shown in the
//   dialog (failure rule a) — also the name rule (`check_name`). An empty name becomes the ID end, as the daemon names an incoming PC.
// ★[Add] is the trust-changing step★ behind unheld openers, so it waits out the hold (HOLD_MS — `useHold` + the click-time move stamp)
//   after the dialog opens, after the window comes to the front or becomes visible, after the dialog is on top again (a modal above it
//   closed) and when it comes back after a refused add; the dialog shows the full grouped ID it adds. ADR-0484: an ID edit, a scroll or
//   a resize does not hold it — the open dialog means the person is looking at it.
//   A new press of an opener is a new dialog (`PcDialogHost`), so a changed prefill is held again.
// ★After [Add] the dialog waits for the new PC★ — fields read-only — and closes when the pushed state shows that PC `online` or
//   `refused` (the row then says connected, or requested and waiting for the other PC). The wait starts when the `peers.add` answer
//   arrives, bounded by [`CONNECT_WAIT_MS`]; past it the dialog says no response: [Close] keeps the PC listed, [Try again] asks for a
//   dial now (`peers.redial`) and waits again. A PC that connects after that closes the dialog too.
// ★With the peer link not up★ (switch off, every method off, endpoint error) the dialog says how to turn it on, and [Add] adds without
//   waiting and closes; if the link goes down while it waits, the dialog says so and offers only [Close] — a redial would be refused.
// ★[Cancel] while it waits removes only the entry this dialog added★: `peers.remove` with the `entry` token `peers.add` answered. The
//   daemon checks the token under its store lock before it revokes anything: no row → "already removed", a row from another add (or
//   from before a daemon restart) → "stays in the list"; removed but not saved → the restart warning. Each of those stays with [Close].
//   Only that button is "Cancel"; every other dismiss button is "Close" (PRD R6).
// ★While it adds, waits, retries or cancels, Esc and a press on the backdrop do nothing★ — a stray press must not remove the PC it just
//   added, nor leave the dialog without the outcome; otherwise they close it like [Close].
// ADR-0394

import { useEffect, useId, useRef, useState } from 'react'

import type { PeerState } from '../../../../crates/engram-dashboard-protocol/bindings/PeerState'
import { BusCommandError } from '../../../api/agentClient'
import { runAsHuman } from '../../../commands/registry'
import { t, type StringKey } from '../../../i18n'
import { useLanguage } from '../../../i18n/react'
import { usePeerStore } from '../../../store/peerStore'
import { Modal } from '../../../components/ui/Modal'
import { DialogField, PlainButton } from './ConfirmDialog'
import {
  Btn,
  groupId,
  input,
  MoveClockContext,
  muted,
  NoticeLine,
  Outside,
  Sentence,
  useHold,
  type MoveClock,
  type Notice,
} from './peerUi'

/**
 * How long the add dialog waits for the new PC, from the `peers.add` answer: the daemon's connect deadline (`CONNECT_TIMEOUT`, 20 s, in
 * `link/peer/runtime.rs` — it starts at the dial, a little after the answer) + 5 s for the daemon's queue and the push. The 5 s is an
 * assumption, not measured; the value is open (PRD O1).
 */
export const CONNECT_WAIT_MS = 25_000

/** The canonical text of a typed PC ID (the daemon's `PeerId::parse` forms, after the trim `peers.add` applies), else `null`. */
export function parsePeerId(text: string): string | null {
  const digits = text.trim().split(' ').join('')
  return /^[0-9a-fA-F]{64}$/.test(digits) ? digits.toLowerCase() : null
}

type Phase =
  /** The fields are editable. */
  | 'form'
  /** `peers.add` is on its way. */
  | 'adding'
  /** Waiting for the new PC to answer. */
  | 'connecting'
  | 'noResponse'
  /** `peers.redial` is on its way. */
  | 'retrying'
  /** `peers.remove --entry` is on its way. */
  | 'cancelling'
  /** The peer link went down while the dialog waited. */
  | 'down'
  /** The cancel's outcome (or a refusal) is shown with [Close]. */
  | 'ended'

type Outcome = 'removeNotSaved' | 'alreadyRemoved' | 'staysListed' | 'noEntry'
const OUTCOME_KEY = {
  noEntry: 'pcLink.noEntry',
  removeNotSaved: 'pcLink.removeNotSaved',
  alreadyRemoved: 'pcLink.alreadyRemoved',
  staysListed: 'pcLink.staysListed',
} as const satisfies Record<Outcome, StringKey>

/**
 * What each phase leads with — where the focus goes when the focused button left with the old phase. The form after a refused add
 * leads with the ID field, not [Add] (a held Enter must not repeat on it); the first open leads with the ID field too.
 */
const LEADS_WITH: Record<Phase, string> = {
  form: 'pc-add-id',
  adding: 'pc-add-connecting',
  connecting: 'pc-add-connecting',
  cancelling: 'pc-add-connecting',
  noResponse: 'pc-add-retry',
  retrying: 'pc-add-retry',
  down: 'pc-add-close',
  ended: 'pc-add-close',
}

function failed(e: unknown): Notice {
  return { kind: 'failed', message: e instanceof Error ? e.message : String(e) }
}

export function AddPcDialog({
  prefill,
  state,
  onClose,
}: {
  prefill?: { id: string; name: string | null }
  state: PeerState
  onClose: () => void
}) {
  const lang = useLanguage()
  const [idText, setIdText] = useState(prefill?.id ?? '')
  const [nameText, setNameText] = useState(prefill?.name ?? '')
  const [addressText, setAddressText] = useState('')
  const [phase, setPhase] = useState<Phase>('form')
  // The PC this dialog added and the entry token `peers.add` answered for it.
  const added = useRef<{ id: string; entry: string } | null>(null)
  // Bumped each time a wait starts — the wait timer runs per wait.
  const [wait, setWait] = useState(0)
  const [refusal, setRefusal] = useState<Notice | undefined>(undefined)
  const [outcome, setOutcome] = useState<Outcome | null>(null)
  // The state as of now, for the answer of a command started from an older render.
  const latest = useRef(state)
  latest.current = state

  const box = useRef<HTMLDivElement>(null)
  const idField = useRef<HTMLInputElement>(null)
  const moveClock = useRef<MoveClock>({ last: -Infinity }).current
  // Bumped each time the window comes to the front or becomes visible — the click that brings it forward must not land on [Add].
  const [front, setFront] = useState(0)
  // Bumped each time the dialog is on top of the window again (a modal above it closed).
  const [onTop, setOnTop] = useState(0)
  const parsed = parsePeerId(idText)
  // The phase too: an [Add] that comes back (a refused add) waits out the hold again.
  const held = useHold(`${lang}|${front}|${onTop}|${phase}`, moveClock)
  const titleId = useId()
  const idInput = useId()
  const idHint = useId()
  const nameInput = useId()
  const addressInput = useId()
  const direct = state.network?.direct === true
  const up = state.endpoint === 'up'
  const formError =
    idText.trim() === ''
      ? null
      : parsed === null
        ? t('pcLink.badId')
        : parsed === state.id
          ? t('pcLink.ownId')
          : state.pcs.some(pc => pc.id === parsed)
            ? t('pcLink.alreadyAdded')
            : null

  useEffect(() => {
    idField.current?.focus()
  }, [])
  useEffect(() => {
    const again = () => {
      moveClock.last = performance.now()
      setFront(n => n + 1)
    }
    const visible = () => {
      if (document.visibilityState === 'visible') again()
    }
    window.addEventListener('focus', again)
    document.addEventListener('visibilitychange', visible)
    return () => {
      window.removeEventListener('focus', again)
      document.removeEventListener('visibilitychange', visible)
    }
  }, [moveClock])
  // A phase change replaces the buttons, and a push turning External direct off takes the address field away: when the focused one
  //   went with them, the focus goes to what the phase leads with — never to the body, where Esc and Tab would miss the dialog. While a modal above makes this dialog inert it cannot take the focus; it is
  //   placed when this dialog is on top again (the upper modal's own focus return finds the gone button and gives up).
  const lead = () => {
    const el = box.current
    if (el === null || el.contains(document.activeElement) || el.closest('[inert]') !== null) return
    el.querySelector<HTMLElement>(`[data-testid="${LEADS_WITH[phase]}"]`)?.focus()
  }
  const focusedPhase = useRef(phase)
  useEffect(() => {
    if (focusedPhase.current === phase) return
    focusedPhase.current = phase
    lead()
  }, [phase]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    if (!direct) lead()
  }, [direct]) // eslint-disable-line react-hooks/exhaustive-deps

  // The wait: from the answer of `peers.add` (or `peers.redial`) to CONNECT_WAIT_MS later.
  const waiting = phase === 'connecting'
  useEffect(() => {
    if (!waiting) return
    const timer = setTimeout(() => setPhase(p => (p === 'connecting' ? 'noResponse' : p)), CONNECT_WAIT_MS)
    return () => clearTimeout(timer)
  }, [waiting, wait])

  // The pushed state decides: the new PC answered (close), or the peer link went down (no wait can end well).
  useEffect(() => {
    const pc = added.current === null ? undefined : state.pcs.find(p => p.id === added.current!.id)
    // Also after "no response": a PC that connects late closes it, as its row then says connected.
    if ((phase === 'connecting' || phase === 'noResponse' || phase === 'retrying') && (pc?.online === 'online' || pc?.online === 'refused')) {
      onClose()
      return
    }
    if ((phase === 'connecting' || phase === 'noResponse') && state.endpoint !== 'up') {
      setRefusal(undefined)
      setPhase('down')
    }
  }, [state, phase]) // eslint-disable-line react-hooks/exhaustive-deps

  const add = async () => {
    if (parsed === null || formError !== null) return
    const id = parsed
    const name = nameText.trim() === '' ? id.slice(-8) : nameText.trim()
    const address = direct ? addressText.trim() : ''
    setRefusal(undefined)
    setPhase('adding')
    let answer: unknown
    try {
      answer = await runAsHuman('peers.add', { id, name, ...(address !== '' ? { address } : {}) })
    } catch (e) {
      // The list may hold that ID by now (added elsewhere since this dialog's state): read it, so the check above says "already added"
      //   from the list itself, whatever code and words the daemon refused with.
      await usePeerStore.getState().read()
      const listed = usePeerStore.getState().state?.pcs.some(pc => pc.id === id) === true
      setRefusal(listed ? undefined : failed(e))
      setPhase('form')
      return
    }
    const entry = (answer as { entry?: unknown } | null)?.entry
    if (latest.current.endpoint !== 'up') {
      onClose()
      return
    }
    if (typeof entry !== 'string' || entry.trim() === '') {
      // Without the token [Cancel] could remove an entry this dialog did not add — the PC stays listed, the row shows it.
      setOutcome('noEntry')
      setPhase('ended')
      return
    }
    added.current = { id, entry }
    setWait(n => n + 1)
    setPhase('connecting')
  }

  const retry = async () => {
    const pc = added.current
    if (pc === null) return
    setRefusal(undefined)
    setPhase('retrying')
    try {
      await runAsHuman('peers.redial', { id: pc.id })
    } catch (e) {
      setRefusal(failed(e))
      setPhase('noResponse')
      return
    }
    setWait(n => n + 1)
    setPhase('connecting')
  }

  const cancel = async () => {
    const pc = added.current
    if (pc === null) return
    setPhase('cancelling')
    try {
      const answer = await runAsHuman('peers.remove', { id: pc.id, entry: pc.entry })
      if ((answer as { saved?: unknown } | null)?.saved !== false) {
        onClose()
        return
      }
      setOutcome('removeNotSaved')
    } catch (e) {
      const code = e instanceof BusCommandError ? e.code : null
      if (code === 'NOT_FOUND') setOutcome('alreadyRemoved')
      else if (code === 'CONFLICT') setOutcome('staysListed')
      else setRefusal(failed(e))
    }
    setPhase('ended')
  }

  const dismissible = phase === 'form' || phase === 'noResponse' || phase === 'down' || phase === 'ended'
  const readOnly = phase !== 'form'
  const turnOn = (
    <div role="alert" data-testid="pc-add-turn-on" style={{ margin: '0 0 8px' }}>
      <div>{t('pcLink.turnOnHint')}</div>
      {state.endpoint === 'error' && state.endpoint_error !== null && (
        <div>
          <Sentence text={t('peers.endpointError', { error: '{error}' })} values={{ error: state.endpoint_error }} />
        </div>
      )}
    </div>
  )

  return (
    <Modal
      testId="pc-add-overlay"
      labelledBy={titleId}
      maxWidth={460}
      fill
      onBackdrop={dismissible ? onClose : undefined}
      onTopAgain={() => {
        moveClock.last = performance.now()
        setOnTop(n => n + 1)
        lead()
      }}
      onKeyDown={e => {
        if (e.key === 'Escape') {
          e.preventDefault()
          e.stopPropagation()
          if (dismissible) onClose()
        }
      }}
    >
      <MoveClockContext.Provider value={moveClock}>
        <div ref={box} data-testid="pc-add-dialog">
          <h2 id={titleId} style={{ fontSize: 13, margin: '0 0 8px' }}>
            {t('pcLink.addPc')}
          </h2>
          <DialogField label={t('pcLink.id')} inputId={idInput}>
            <input
              ref={idField}
              id={idInput}
              data-testid="pc-add-id"
              aria-describedby={idHint}
              aria-invalid={phase === 'form' && formError !== null ? true : undefined}
              readOnly={readOnly}
              spellCheck={false}
              style={{ ...input, fontFamily: 'var(--font-mono, monospace)' }}
              value={idText}
              onChange={e => {
                setIdText(e.target.value)
                setRefusal(undefined)
              }}
            />
            <div id={idHint} style={muted}>
              {t('pcLink.idHint')}
            </div>
            {parsed !== null && (
              <div data-testid="pc-add-grouped">
                <Outside mono>{groupId(parsed)}</Outside>
              </div>
            )}
            {phase === 'form' && formError !== null && (
              <div role="alert" data-testid="pc-add-id-error" style={{ color: 'var(--status-danger)' }}>
                {formError}
              </div>
            )}
          </DialogField>
          <DialogField label={t('pcLink.name')} inputId={nameInput}>
            <input
              id={nameInput}
              data-testid="pc-add-name"
              readOnly={readOnly}
              style={input}
              value={nameText}
              placeholder={parsed !== null ? parsed.slice(-8) : undefined}
              onChange={e => {
                setNameText(e.target.value)
                setRefusal(undefined)
              }}
            />
          </DialogField>
          {direct && (
            <DialogField label={t('peers.address')} inputId={addressInput}>
              <input
                id={addressInput}
                data-testid="pc-add-address"
                readOnly={readOnly}
                style={input}
                value={addressText}
                onChange={e => {
                  setAddressText(e.target.value)
                  setRefusal(undefined)
                }}
              />
            </DialogField>
          )}
          {!up && (phase === 'form' || phase === 'adding') && turnOn}
          {phase === 'down' && turnOn}
          {(phase === 'noResponse' || phase === 'retrying') && (
            <div role="alert" data-testid="pc-add-no-response" style={{ margin: '0 0 8px' }}>
              {t('pcLink.noResponse')}
            </div>
          )}
          {outcome !== null && (
            <div role="alert" data-testid="pc-add-outcome" style={{ margin: '0 0 8px' }}>
              {t(OUTCOME_KEY[outcome])}
            </div>
          )}
          <NoticeLine notice={refusal} />
          <div style={{ display: 'flex', flexWrap: 'wrap', justifyContent: 'flex-end', gap: 6, marginTop: 8 }}>
            {phase === 'form' && (
              <>
                <PlainButton testId="pc-add-close" onClick={onClose}>
                  {t('pcLink.close')}
                </PlainButton>
                <Btn guarded testId="pc-add-submit" off={held || parsed === null || formError !== null} onClick={() => void add()}>
                  {t('pcLink.add')}
                </Btn>
              </>
            )}
            {(phase === 'adding' || phase === 'connecting' || phase === 'cancelling') && (
              <>
                <PlainButton testId="pc-add-cancel" off={phase !== 'connecting'} onClick={() => void cancel()}>
                  {t('peers.cancel')}
                </PlainButton>
                <Btn testId="pc-add-connecting" off onClick={() => {}}>
                  <span aria-hidden="true">◐ </span>
                  {t('pcLink.connecting')}
                </Btn>
              </>
            )}
            {(phase === 'noResponse' || phase === 'retrying') && (
              <>
                <PlainButton testId="pc-add-close" off={phase === 'retrying'} onClick={onClose}>
                  {t('pcLink.close')}
                </PlainButton>
                <Btn testId="pc-add-retry" off={phase === 'retrying'} onClick={() => void retry()}>
                  {t('pcLink.tryAgain')}
                </Btn>
              </>
            )}
            {(phase === 'down' || phase === 'ended') && (
              <PlainButton testId="pc-add-close" onClick={onClose}>
                {t('pcLink.close')}
              </PlainButton>
            )}
          </div>
        </div>
      </MoveClockContext.Provider>
    </Modal>
  )
}

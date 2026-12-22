// ADR-0463: the add dialog of the PC connection tab (PRD R6) — "Add PC", a nearby PC's [Add] or a tried-to-connect PC's [Add]
//   open it, empty or prefilled.
// ★Nothing is sent for an ID or a name the dialog can tell is wrong★: the ID is checked in the daemon's `PeerId::parse` forms (spaces
//   dropped, 64 hex digits in either case), then against this PC's own ID and the listed PCs; the name against the daemon's name rule
//   (`pcName.ts`). Every other refusal is the daemon's, shown in the dialog (failure rule a) — also a name the daemon still refuses. An
//   empty name becomes the ID end.
// ★[Add] is the trust-changing step★ behind unheld openers, so it waits out the hold (HOLD_MS — `useHold` + the click-time move stamp)
//   after the dialog opens, after the window comes to the front or becomes visible, after the dialog is on top again (a modal above it
//   closed) and when it comes back after a refused or unanswered add; the dialog shows the full grouped ID it adds. ADR-0484: an ID
//   edit, a scroll or a resize does not hold it — the open dialog means the person is looking at it.
//   A new press of an opener is a new dialog (`PcDialogHost`), so a changed prefill is held again.
// ★A button whose spot held another action before the last phase change is held the same way★ (Close → Cancel when the wait starts or
//   the entry token arrives, the wait's Connecting… → Try again); a button that keeps its action keeps working. [Close] is never
//   held: it is the way out while Esc does nothing.
// ★Every send waits on the dialog's one lock group★ (`useDaemonWait`, settings-ui rule 6): [Add] "Adding…", [Try again] "Retrying…",
//   [Cancel] "Cancelling…", each with its own deadline; [Close] stays on while one waits (what landed stays; the outcome is then only
//   logged). ★No answer in time infers nothing★: the dialog keeps its fields and says the change may or may not have been made, and the
//   button that waited and [Close] are on again — a repeat is safe (an add that landed is refused as already trusted, a cancel that
//   landed as already removed, a redial is harmless).
// ★After [Add] the dialog waits for the new PC★ — fields read-only — and closes when the pushed state shows that PC `online` or
//   `refused` (the row then says connected, or requested and waiting for the other PC). The wait starts when the `peers.add` answer
//   arrives, bounded by [`CONNECT_WAIT_MS`]; past it the dialog says no response: [Close] keeps the PC listed, [Try again] asks for a
//   dial now (`peers.redial`) and waits again. A PC that connects after that closes the dialog too.
// ★The daemon's state wins (A5)★: from an [Add] press until a refusal of it, a pushed list that holds the submitted ID while the ID field
//   still holds it takes the dialog to its wait (the added path), also after no answer; the answer of a repeat [Add] is then dropped,
//   only the first add's own entry token is taken up. Reached without the token, the wait offers [Close], not [Cancel]. A repeat refused
//   while the list holds the ID says "already added". Once the dialog closes its run leaves the panel's wait scope, so no leave waits
//   for that later answer.
// ★With the peer link not up★ (switch off, every method off, endpoint error) the dialog says how to turn it on, and [Add] adds without
//   waiting and closes; if the link goes down while it waits, the dialog says so and offers only [Close] — a redial would be refused;
//   when it is up again with the PC still listed, the wait starts again.
// ★[Cancel] while it waits removes only the entry this dialog added★: `peers.remove` with the `entry` token `peers.add` answered. The
//   daemon checks the token under its store lock before it revokes anything: no row → "already removed", a row from another add (or
//   from before a daemon restart) → "stays in the list"; removed but not saved → the restart warning. Each of those stays with [Close].
//   Only that button is "Cancel"; every other dismiss button is "Close" (PRD R6).
// ★While it adds, waits, retries or cancels, Esc does nothing★ — a stray key must not remove the PC it just added, nor leave the dialog
//   without the outcome; otherwise it closes it like [Close]. A press on the backdrop never closes it (`Modal`).
// ADR-0394

import { useEffect, useId, useRef, useState } from 'react'

import type { PeerState } from '../../../../crates/engram-dashboard-protocol/bindings/PeerState'
import { BusCommandError } from '../../../api/agentClient'
import { runAsHuman } from '../../../commands/registry'
import { useDaemonWait, WaitLabel } from '../../../components/ui/daemonWait'
import { t, type StringKey } from '../../../i18n'
import { useLanguage } from '../../../i18n/react'
import { usePeerStore } from '../../../store/peerStore'
import { Modal } from '../../../components/ui/Modal'
import { DialogField, PlainButton } from './ConfirmDialog'
import { pcNameError } from './pcName'
import {
  Btn,
  groupId,
  input,
  MoveClockContext,
  muted,
  NoticeLine,
  Outside,
  peerCall,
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
  /** `peers.remove --entry` is on its way, or got no answer. */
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
 * What each phase leads with — where the focus goes when the focused button left with the old phase. The form after an add that came
 * back (refused or unanswered) leads with the ID field, not [Add] (a held Enter must not repeat on it); the first open leads with the
 * ID field too.
 */
const LEADS_WITH: Record<Phase, string> = {
  form: 'pc-add-id',
  adding: 'pc-add-submit',
  connecting: 'pc-add-connecting',
  cancelling: 'pc-add-cancel',
  noResponse: 'pc-add-retry',
  retrying: 'pc-add-retry',
  down: 'pc-add-close',
  ended: 'pc-add-close',
}

/** The action a button spot holds — the left one dismisses or cancels, the right one acts. */
type Spot = 'close' | 'cancel' | 'add' | 'retry' | 'connecting' | null

const NO_ANSWER: Notice = { kind: 'line', key: 'pcLink.noAnswerChange' }

/** The `entry` token of a `peers.add` answer, else `null`. */
function entryOf(answer: unknown): string | null {
  const entry = (answer as { entry?: unknown } | null)?.entry
  return typeof entry === 'string' && entry.trim() !== '' ? entry : null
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
  // The PC this dialog added and the entry token `peers.add` answered for it — `null` while the token is not known (the added path
  //   taken by a push). The ref is set with the state, for the answers that arrive before the next render.
  const [added, setAdded] = useState<{ id: string; entry: string | null } | null>(null)
  const addedNow = useRef(added)
  const take = (pc: { id: string; entry: string | null }) => {
    addedNow.current = pc
    setAdded(pc)
  }
  // The ID of the last [Add] not refused — a push listing it takes the added path (head, A5); `null` = none.
  const [submitted, setSubmitted] = useState<string | null>(null)
  const submittedNow = useRef(submitted)
  const submit = (id: string | null) => {
    submittedNow.current = id
    setSubmitted(id)
  }
  // The ID whose add got no answer: a later [Add] of it is a repeat.
  const unanswered = useRef<string | null>(null)
  // A repeat refused while the list held its ID: "already added" for that ID, while the list still holds it.
  const [alreadyAdded, setAlreadyAdded] = useState<string | null>(null)
  // Bumped each time a wait starts — the wait timer runs per wait.
  const [round, setRound] = useState(0)
  const [refusal, setRefusal] = useState<Notice | undefined>(undefined)
  const [outcome, setOutcome] = useState<Outcome | null>(null)
  const wait = useDaemonWait()
  const mounted = useRef(false)
  // The state as of now, for the answer of a command started from an older render.
  const latest = useRef(state)
  latest.current = state
  const broadcasts = usePeerStore(s => s.broadcasts)

  const modalBox = useRef<HTMLDivElement>(null)
  const idField = useRef<HTMLInputElement>(null)
  const moveClock = useRef<MoveClock>({ last: -Infinity }).current
  // Bumped each time the window comes to the front or becomes visible — the click that brings it forward must not land on [Add].
  const [front, setFront] = useState(0)
  // Bumped each time the dialog is on top of the window again (a modal above it closed).
  const [onTop, setOnTop] = useState(0)
  const parsed = parsePeerId(idText)
  const token = added?.entry != null
  // The phase and the token's arrival too: an [Add] that comes back waits out the hold again, and so does a swapped button (head).
  const held = useHold(`${lang}|${front}|${onTop}|${phase}|${token}`, moveClock)
  // The action at each spot, and which spot changed its action at the last change (head).
  const left: Spot = phase === 'connecting' && token ? 'cancel' : 'close'
  const right: Spot =
    phase === 'form' || phase === 'adding'
      ? 'add'
      : phase === 'noResponse' || phase === 'retrying'
        ? 'retry'
        : phase === 'cancelling'
          ? 'cancel'
          : phase === 'connecting'
            ? 'connecting'
            : null
  const turn = `${phase}|${token}`
  const spots = useRef({ turn, left, right, leftSwapped: false, rightSwapped: false })
  if (spots.current.turn !== turn) {
    spots.current = { turn, left, right, leftSwapped: spots.current.left !== left, rightSwapped: spots.current.right !== right }
  }
  const { leftSwapped, rightSwapped } = spots.current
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
          : state.pcs.some(pc => pc.id === parsed) && parsed !== submitted
            ? t('pcLink.alreadyAdded')
            : null
  const idError =
    formError ??
    (parsed !== null && parsed === alreadyAdded && state.pcs.some(pc => pc.id === parsed) ? t('pcLink.alreadyAdded') : null)
  const nameError = pcNameError(nameText.trim())

  useEffect(() => {
    mounted.current = true
    idField.current?.focus()
    return () => {
      mounted.current = false
    }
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
  // A phase change or the token's arrival replaces the buttons, and a push turning External direct off takes the address field away: when the focused one
  //   went with them, the focus goes to what the phase leads with — never to the body, where Esc and Tab would miss the dialog. The focus
  //   on the dialog box itself (a press on its text) stays; `leaveAdd` also moves it off an [Add] that came back. While a modal above
  //   makes this dialog inert it cannot take the focus; it is placed when this dialog is on top again (the upper modal's own focus
  //   return finds the gone button and gives up).
  const lead = (leaveAdd = false) => {
    const el = modalBox.current
    if (el === null || el.closest('[inert]') !== null) return
    const active = document.activeElement
    const onAdd = leaveAdd && active instanceof HTMLElement && active.dataset.testid === 'pc-add-submit'
    if (el.contains(active) && !onAdd) return
    el.querySelector<HTMLElement>(`[data-testid="${LEADS_WITH[phase]}"]`)?.focus()
  }
  // The token's arrival swaps [Close] for [Cancel] within a phase — the same move.
  const focusedTurn = useRef({ phase, token })
  useEffect(() => {
    const from = focusedTurn.current
    if (from.phase === phase && from.token === token) return
    focusedTurn.current = { phase, token }
    lead(from.phase === 'adding' && phase === 'form')
  }, [phase, token]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    if (!direct) lead()
  }, [direct]) // eslint-disable-line react-hooks/exhaustive-deps

  // The wait: from the answer of `peers.add` (or `peers.redial`, or the push that took the added path) to CONNECT_WAIT_MS later.
  const connecting = phase === 'connecting'
  useEffect(() => {
    if (!connecting) return
    const timer = setTimeout(() => setPhase(p => (p === 'connecting' ? 'noResponse' : p)), CONNECT_WAIT_MS)
    return () => clearTimeout(timer)
  }, [connecting, round])

  const startWait = (pc: { id: string; entry: string | null }) => {
    take(pc)
    setRound(n => n + 1)
    setPhase('connecting')
  }

  // The pushed state decides: the new PC answered (close), the peer link went down (no wait can end well) or came back up.
  useEffect(() => {
    const pc = added === null ? undefined : state.pcs.find(p => p.id === added.id)
    // Also after "no response": a PC that connects late closes it, as its row then says connected.
    if ((phase === 'connecting' || phase === 'noResponse' || phase === 'retrying') && (pc?.online === 'online' || pc?.online === 'refused')) {
      onClose()
      return
    }
    if ((phase === 'connecting' || phase === 'noResponse') && state.endpoint !== 'up') {
      setRefusal(undefined)
      setPhase('down')
    } else if (phase === 'down' && state.endpoint === 'up' && pc !== undefined) {
      setRound(n => n + 1)
      setPhase('connecting')
    }
  }, [state, phase]) // eslint-disable-line react-hooks/exhaustive-deps

  // The submitted-ID rule (head, A5): a push — not a read — listing the submitted ID while the field still holds it.
  useEffect(() => {
    const id = submittedNow.current
    if (id === null || parsed !== id || (phase !== 'form' && phase !== 'adding')) return
    if (!state.pcs.some(pc => pc.id === id)) return
    if (latest.current.endpoint !== 'up') {
      onClose()
    } else {
      // An earlier no-answer line is answered by the push.
      setRefusal(undefined)
      startWait({ id, entry: null })
    }
  }, [broadcasts]) // eslint-disable-line react-hooks/exhaustive-deps

  const add = async () => {
    if (parsed === null || idError !== null || nameError !== null) return
    const id = parsed
    const name = nameText.trim() === '' ? id.slice(-8) : nameText.trim()
    const address = direct ? addressText.trim() : ''
    const repeat = unanswered.current === id
    const result = await wait.run(
      async () => {
        setRefusal(undefined)
        setAlreadyAdded(null)
        submit(id)
        setPhase('adding')
        return peerCall('add', () => runAsHuman('peers.add', { id, name, ...(address !== '' ? { address } : {}) }))
      },
      'add',
      { noAnswerLabel: 'pcLink.noAnswerChange' },
    )
    if ('busy' in result || !mounted.current) return
    // A push took the added path meanwhile: only the first add's own token is taken up (head).
    const pushed = addedNow.current
    if (pushed !== null) {
      const entry = 'ok' in result ? entryOf(result.ok) : null
      if (!repeat && entry !== null && pushed.id === id && pushed.entry === null) take({ id, entry })
      return
    }
    if ('noAnswer' in result) {
      unanswered.current = id
      setRefusal(NO_ANSWER)
      setPhase('form')
      return
    }
    if ('failed' in result) {
      // A refused add added nothing; a refused repeat leaves the first one's outcome unknown, so its pushes still count.
      if (!repeat) submit(null)
      // The list may hold that ID by now (added elsewhere since this dialog's state, or by the first add of a repeat): read it, so the
      //   dialog says "already added" from the list itself, whatever code and words the daemon refused with.
      await usePeerStore.getState().read()
      if (!mounted.current || addedNow.current !== null) return
      const listed = usePeerStore.getState().state?.pcs.some(pc => pc.id === id) === true
      setRefusal(listed ? undefined : result.failed)
      if (listed && repeat) setAlreadyAdded(id)
      setPhase('form')
      return
    }
    const entry = entryOf(result.ok)
    if (latest.current.endpoint !== 'up') {
      onClose()
      return
    }
    if (entry === null) {
      // Without the token [Cancel] could remove an entry this dialog did not add — the PC stays listed, the row shows it.
      setOutcome('noEntry')
      setPhase('ended')
      return
    }
    startWait({ id, entry })
  }

  const retry = async () => {
    const pc = addedNow.current
    if (pc === null) return
    const result = await wait.run(
      async () => {
        setRefusal(undefined)
        setPhase('retrying')
        return peerCall('redial', () => runAsHuman('peers.redial', { id: pc.id }))
      },
      'retry',
      { noAnswerLabel: 'pcLink.noAnswerChange' },
    )
    if ('busy' in result || !mounted.current) return
    if ('ok' in result) {
      setRound(n => n + 1)
      setPhase('connecting')
      return
    }
    setRefusal('noAnswer' in result ? NO_ANSWER : result.failed)
    setPhase('noResponse')
  }

  const cancel = async () => {
    const pc = addedNow.current
    if (pc === null || pc.entry === null) return
    const entry = pc.entry
    const refused = { code: null as string | null }
    const result = await wait.run(
      async () => {
        setRefusal(undefined)
        setPhase('cancelling')
        try {
          return await peerCall('addCancel', () => runAsHuman('peers.remove', { id: pc.id, entry }))
        } catch (e) {
          refused.code = e instanceof BusCommandError ? e.code : null
          throw e
        }
      },
      'cancel',
      { noAnswerLabel: 'pcLink.noAnswerChange' },
    )
    if ('busy' in result || !mounted.current) return
    if ('noAnswer' in result) {
      // [Cancel] and [Close] on again, nothing inferred (head).
      setRefusal(NO_ANSWER)
      return
    }
    if ('ok' in result) {
      if ((result.ok as { saved?: unknown } | null)?.saved !== false) {
        onClose()
        return
      }
      setOutcome('removeNotSaved')
    } else if (refused.code === 'NOT_FOUND') setOutcome('alreadyRemoved')
    else if (refused.code === 'CONFLICT') setOutcome('staysListed')
    else setRefusal(result.failed)
    setPhase('ended')
  }

  const dismissible =
    !wait.waiting && (phase === 'form' || phase === 'noResponse' || phase === 'cancelling' || phase === 'down' || phase === 'ended')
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
  // [Close] is the way out and is never held; only a [Cancel] swapped in is.
  const cancelHeld = left === 'cancel' && leftSwapped && held
  const rightHeld = rightSwapped && held

  return (
    <Modal
      testId="pc-add-overlay"
      labelledBy={titleId}
      maxWidth={460}
      fill
      boxRef={modalBox}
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
        <div data-testid="pc-add-dialog">
          <h2 id={titleId} style={{ fontSize: 13, margin: '0 0 8px' }}>
            {t('pcLink.addPc')}
          </h2>
          <DialogField label={t('pcLink.id')} inputId={idInput}>
            <input
              ref={idField}
              id={idInput}
              data-testid="pc-add-id"
              aria-describedby={idHint}
              aria-invalid={phase === 'form' && idError !== null ? true : undefined}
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
            {phase === 'form' && idError !== null && (
              <div role="alert" data-testid="pc-add-id-error" style={{ color: 'var(--status-danger)' }}>
                {idError}
              </div>
            )}
          </DialogField>
          <DialogField label={t('pcLink.name')} inputId={nameInput}>
            <input
              id={nameInput}
              data-testid="pc-add-name"
              aria-invalid={phase === 'form' && nameError !== null ? true : undefined}
              readOnly={readOnly}
              style={input}
              value={nameText}
              placeholder={parsed !== null ? parsed.slice(-8) : undefined}
              onChange={e => {
                setNameText(e.target.value)
                setRefusal(undefined)
              }}
            />
            {phase === 'form' && nameError !== null && (
              <div role="alert" data-testid="pc-add-name-error" style={{ color: 'var(--status-danger)' }}>
                {t(nameError)}
              </div>
            )}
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
          {/* Keyed by spot and action, so a button whose action changes is a new element and the focus leaves with the old one. */}
          <div style={{ display: 'flex', flexWrap: 'wrap', justifyContent: 'flex-end', gap: 6, marginTop: 8 }}>
            {left === 'cancel' ? (
              <PlainButton key="left-cancel" testId="pc-add-cancel" guarded={leftSwapped} off={cancelHeld} onClick={() => void cancel()}>
                {t('peers.cancel')}
              </PlainButton>
            ) : (
              <PlainButton key="left-close" testId="pc-add-close" onClick={onClose}>
                {t('pcLink.close')}
              </PlainButton>
            )}
            {right === 'add' && (
              <Btn
                key="right-add"
                guarded
                testId="pc-add-submit"
                off={phase !== 'form' || held || wait.waiting || parsed === null || idError !== null || nameError !== null}
                onClick={() => void add()}
              >
                <WaitLabel wait={wait} tag="add" label={t('pcLink.add')} busyLabel={t('pcLink.adding')} />
              </Btn>
            )}
            {right === 'connecting' && (
              <Btn key="right-connecting" testId="pc-add-connecting" off onClick={() => {}}>
                <span aria-hidden="true">◐ </span>
                {t('pcLink.connecting')}
              </Btn>
            )}
            {right === 'retry' && (
              <Btn
                key="right-retry"
                guarded={rightSwapped}
                testId="pc-add-retry"
                off={wait.waiting || rightHeld}
                onClick={() => void retry()}
              >
                <WaitLabel wait={wait} tag="retry" label={t('pcLink.tryAgain')} busyLabel={t('pcLink.retrying')} />
              </Btn>
            )}
            {right === 'cancel' && (
              <PlainButton
                key="right-cancel"
                testId="pc-add-cancel"
                guarded={rightSwapped}
                off={wait.waiting || rightHeld}
                onClick={() => void cancel()}
              >
                <WaitLabel wait={wait} tag="cancel" label={t('peers.cancel')} busyLabel={t('pcLink.cancelling')} />
              </PlainButton>
            )}
          </div>
        </div>
      </MoveClockContext.Provider>
    </Modal>
  )
}

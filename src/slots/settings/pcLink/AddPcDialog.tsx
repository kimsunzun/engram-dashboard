// ADR-0463: the add dialog of the PC connection tab (PRD R6) — "Add PC", a nearby PC's [Add] or a tried-to-connect PC's [Add]
//   open it, empty or prefilled.
// ★Nothing is sent for an ID or a name the dialog can tell is wrong★: the ID is checked in the daemon's `PeerId::parse` forms (spaces
//   dropped, 64 hex digits in either case), then against this PC's own ID, the listed PCs and the phones on the list or asking to connect
//   (a phone added as a PC could only send mail, and could not be added as a phone until it is removed); the name against the daemon's name rule
//   (`pcName.ts`). Every other refusal is the daemon's, shown in the dialog (failure rule a) — also a name the daemon still refuses. An
//   empty name becomes the ID end.
// ★[Add] is the trust-changing step★ and works on the first press (ADR-0547); what protects it is the whole ID in the field, written in groups
//   of four once it is one. A new press of an opener is a new dialog (`PcDialogHost`).
// ★Every send waits on the dialog's one lock group★ (`useDaemonWait`, settings-ui rule 6): [Add] "Adding…", [Try again] "Retrying…",
//   [Cancel adding] "Cancelling…", each with its own deadline; [Close] stays on while one waits (what landed stays; a failure is then said in the
//   popup, unless the dialog closed because the list shows the PC). ★No answer in time infers nothing★: the dialog keeps its fields and says the change may
//   have been made, and the button that waited and [Close] are on again — a repeat is safe (an add that landed is refused as already trusted, a cancel that
//   landed finds nothing and is done, a redial is harmless).
// ★After [Add] the dialog waits for the new PC★ — the fields give way to what it waits for (ui-rules R28) — and closes when the pushed state shows that PC `online` or
//   `refused` (the row then says connected, or requested and waiting for the other PC). The wait starts when the `peers.add` answer
//   arrives, bounded by [`CONNECT_WAIT_MS`]; past it the dialog says no response: [Close] keeps the PC listed, [Try again] asks for a
//   dial now (`peers.redial`) and waits again. A PC that connects after that closes the dialog too.
// ★The daemon's state wins (A5)★: from an [Add] press until a refusal of it, a pushed list that holds the submitted ID while the ID field
//   still holds it takes the dialog to its wait (the added path), also after no answer; the answer of a repeat [Add] is then dropped,
//   only the first add's own entry token is taken up. Reached without the token, the wait offers no [Cancel adding]. A repeat refused
//   while the list holds the ID says "already added". Once the dialog closes its run leaves the panel's wait scope, so no leave waits
//   for that later answer.
// ★With the peer link not up★ (every method off, endpoint error; the switch, if it goes off while the dialog is open) the dialog says why, as the page
//   does ([`NotLinkingText`]), and [Add] adds without waiting and closes; if the link goes down while it waits, the dialog says so and offers only [Close] — a redial would be refused;
//   when it is up again with the PC still listed, the wait starts again.
// ★While the daemon is not reached★ nothing here can tell whether the new PC answers or why none can link: the wait pauses and no reason is said. Its buttons
//   stay on (ADR-0607).
// ★[Cancel adding] is a button of its own, left of [Close]★, which stays where it is with the same meaning: the token can arrive in the
//   middle of a press aimed at [Close], and one spot that turned from Close into Cancel would remove the PC. ★It removes only the entry this
//   dialog added★: `peers.remove` with the `entry` token `peers.add` answered. The
//   daemon checks the token under its store lock before it revokes anything: no row, or a row from another add (or from before a daemon
//   restart), is refused. ★After a refusal the dialog says that the PC stays in the list★ — it is trusted and may connect — with [Close]. Only no row in a
//   list read again that counts (`listLacks`) is done: with a list it could not take in the daemon finds no row either, and the PC is still in the file. The
//   restart warning of one removed but not saved stays with [Close] too.
//   The button that dismisses the form says "Cancel" while nothing was sent, else "Close": it does not take back an [Add] that may have landed.
// ★While it adds, waits, retries or cancels, Esc does nothing★ — a stray key must not remove the PC it just added, nor leave the dialog
//   without the outcome; otherwise it closes it like [Close]. A press on the backdrop never closes it (`Modal`).
// ADR-0394

import { useEffect, useRef, useState, type ReactNode } from 'react'

import type { PeerState } from '../../../../crates/engram-dashboard-protocol/bindings/PeerState'
import { runAsHuman } from '../../../commands/registry'
import { Button } from '../../../components/ui/Button'
import { useDaemonWait } from '../../../components/ui/daemonWait'
import { Dialog } from '../../../components/ui/Dialog'
import { TextArea, TextField } from '../../../components/ui/Field'
import { SendButton } from '../../../components/ui/SendButton'
import { Spinner } from '../../../components/ui/Spinner'
import { t, type StringKey } from '../../../i18n'
import { useLanguage } from '../../../i18n/react'
import { isNoAnswer } from '../../../lib/refusalCode'
import { usePeerStore } from '../../../store/peerStore'
import { listLacks, useBlocked } from './pageBlock'
import { pcNameError } from './pcName'
import { DialogLine, groupId, isNotFound, noticeOfFailure, NotLinkingText, pcsMayLink, peerCall, refusedAt, Sentence, stateNow, useForgetNotice, type Notice } from './peerUi'

/**
 * How long the add dialog waits for the new PC, from the `peers.add` answer: the daemon's connect deadline (`CONNECT_TIMEOUT`, 20 s, in
 * `link/peer/runtime.rs` — it starts at the dial, a little after the answer) + 5 s for the daemon's queue and the push. The 5 s is an
 * assumption, not measured; the value is open (PRD O1).
 */
export const CONNECT_WAIT_MS = 25_000

/** The canonical text of a typed PC ID (the daemon's `PeerId::parse` forms, and line breaks — what is sent is this text), else `null`. */
export function parsePeerId(text: string): string | null {
  const digits = text.trim().split(/[ \r\n]+/).join('')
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

type Outcome = 'removeNotSaved' | 'noEntry' | 'staysListed'
const OUTCOME_KEY = {
  staysListed: 'pcLink.staysListed',
  noEntry: 'pcLink.noEntry',
  removeNotSaved: 'pcLink.removeNotSaved',
} as const satisfies Record<Outcome, StringKey>

/**
 * What each phase leads with — where the focus goes when the focused button left with the old phase. The form after an add that came
 * back (refused or unanswered) leads with the ID field, not [Add] (a held Enter must not repeat on it); the first open leads with the
 * ID field too. `null` = the dialog box.
 */
const LEADS_WITH: Record<Phase, string | null> = {
  form: 'pc-add-id',
  adding: 'pc-add-submit',
  // The dialog box: a key still held from [Add] must press nothing.
  connecting: null,
  cancelling: 'pc-add-cancel',
  noResponse: 'pc-add-retry',
  retrying: 'pc-add-retry',
  down: 'pc-add-close',
  ended: 'pc-add-close',
}

/** An ID as its field shows it: in groups of four once it is whole, so it can be compared. */
function idShown(text: string): string {
  const id = parsePeerId(text)
  return id === null ? text : groupId(id)
}

/** `id` is a phone's, as far as this PC knows: one on its list, or one that asked to connect this run. */
function isPhoneId(state: PeerState, id: string): boolean {
  return state.phones?.some(phone => phone.id === id) === true || state.knocks.some(knock => knock.kind === 'phone' && knock.id === id)
}

/** The list as the daemon last said it has the PC `id`. */
function isListed(id: string): boolean {
  return usePeerStore.getState().state?.pcs.some(pc => pc.id === id) === true
}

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
  // Re-render on a language switch — every text here is made at render (ADR-0373).
  useLanguage()
  const [idText, setIdText] = useState(() => idShown(prefill?.id ?? ''))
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
  const blocked = useBlocked()
  useForgetNotice(refusal, () => setRefusal(undefined))
  /** The daemon's state shows what the run that is out was for: its refusal — of a repeated [Add], of a redial — is nobody's failure then. */
  const landed = useRef(false)
  // ADR-0607 decision 6: in an open dialog the failure stays in the dialog.
  const wait = useDaemonWait({ saidBy: ({ there }) => there || landed.current })
  const mounted = useRef(false)
  const closeLanded = () => {
    landed.current = true
    onClose()
  }
  // The state as of now, for the answer of a command started from an older render.
  const latest = useRef(state)
  latest.current = state
  const broadcasts = usePeerStore(s => s.broadcasts)
  const unreached = usePeerStore(s => s.unreached)

  const modalBox = useRef<HTMLDivElement>(null)
  const idField = useRef<HTMLTextAreaElement>(null)
  const parsed = parsePeerId(idText)
  const direct = state.network?.direct === true
  const up = pcsMayLink(state)
  const formError =
    idText.trim() === ''
      ? null
      : parsed === null
        ? t('pcLink.badId')
        : parsed === state.id
          ? t('pcLink.ownId')
          : state.pcs.some(pc => pc.id === parsed) && parsed !== submitted
            ? t('pcLink.alreadyAdded')
            : isPhoneId(state, parsed)
              ? t('phones.notPc')
              : null
  const idError =
    formError ??
    (parsed !== null && parsed === alreadyAdded && state.pcs.some(pc => pc.id === parsed) ? t('pcLink.alreadyAdded') : null)
  const nameError = pcNameError(nameText.trim())
  const refused = refusedAt(refusal)
  /** What the daemon refused about the value of a field. */
  const refusedIn = (field: 'id' | 'name' | 'address') => (refused?.field === field ? refused.words : null)
  // The name it was, or will be, added under.
  const shownName = nameText.trim() !== '' ? nameText.trim() : (parsed ?? '').slice(-8)

  useEffect(() => {
    mounted.current = true
    idField.current?.focus()
    return () => {
      mounted.current = false
    }
  }, [])
  // A phase change replaces the fields and buttons: when the focused one went with them, the focus goes to what the phase leads with —
  //   never to the body, where Esc and Tab would miss the dialog. The focus
  //   on the dialog box itself (a press on its text) stays; `leaveAdd` also moves it off an [Add] that came back. While a modal above
  //   makes this dialog inert it cannot take the focus; it is placed when this dialog is on top again (the upper modal's own focus
  //   return finds the gone button and gives up).
  const lead = (leaveAdd = false) => {
    const el = modalBox.current
    if (el === null || el.closest('[inert]') !== null) return
    const active = document.activeElement
    const onAdd = leaveAdd && active instanceof HTMLElement && active.dataset.testid === 'pc-add-submit'
    if (el.contains(active) && !onAdd) return
    const leading = LEADS_WITH[phase]
    ;(leading === null ? el : el.querySelector<HTMLElement>(`[data-testid="${leading}"]`))?.focus()
  }
  const focusedPhase = useRef(phase)
  useEffect(() => {
    const from = focusedPhase.current
    if (from === phase) return
    focusedPhase.current = phase
    lead(from === 'adding' && phase === 'form')
  }, [phase]) // eslint-disable-line react-hooks/exhaustive-deps

  // The wait: from the answer of `peers.add` (or `peers.redial`, or the push that took the added path) to CONNECT_WAIT_MS later.
  const connecting = phase === 'connecting'
  // While the page is blocked or the daemon not reached nothing here can tell whether that PC answers: the wait starts over after it.
  const paused = blocked || unreached
  useEffect(() => {
    if (!connecting || paused) return
    const timer = setTimeout(() => setPhase(p => (p === 'connecting' ? 'noResponse' : p)), CONNECT_WAIT_MS)
    return () => clearTimeout(timer)
  }, [connecting, round, paused])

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
      closeLanded()
      return
    }
    if ((phase === 'connecting' || phase === 'noResponse') && !up) {
      setRefusal(undefined)
      setPhase('down')
    } else if (phase === 'down' && up && pc !== undefined) {
      setRound(n => n + 1)
      setPhase('connecting')
    }
  }, [state, phase]) // eslint-disable-line react-hooks/exhaustive-deps

  // The submitted-ID rule (head, A5): a push — not a read — listing the submitted ID while the field still holds it.
  useEffect(() => {
    const id = submittedNow.current
    if (id === null || parsed !== id || (phase !== 'form' && phase !== 'adding')) return
    if (!state.pcs.some(pc => pc.id === id)) return
    if (!pcsMayLink(latest.current)) {
      closeLanded()
    } else {
      // An earlier no-answer line is answered by the push.
      landed.current = true
      setRefusal(undefined)
      startWait({ id, entry: null })
    }
  }, [broadcasts]) // eslint-disable-line react-hooks/exhaustive-deps

  const add = async () => {
    if (parsed === null || idError !== null || nameError !== null || blocked) return
    const id = parsed
    const name = nameText.trim() === '' ? id.slice(-8) : nameText.trim()
    const address = direct ? addressText.trim() : ''
    const repeat = unanswered.current === id
    const result = await wait.run(
      async () => {
        landed.current = false
        setRefusal(undefined)
        setAlreadyAdded(null)
        submit(id)
        setPhase('adding')
        try {
          return await peerCall('add', () => runAsHuman('peers.add', { id, name, ...(address !== '' ? { address } : {}) }))
        } catch (e) {
          if (isNoAnswer(e)) throw e
          // A refused add added nothing; a refused repeat leaves the first one's outcome unknown, so its pushes still count.
          if (!repeat) submit(null)
          // The list may hold that ID by now (added elsewhere since this dialog's state, or by the first add of a repeat): read it, so the
          //   dialog says "already added" from the list itself, whatever code and words the daemon refused with. Within the run: a dialog closed
          //   meanwhile leaves the refusal to the popup.
          await usePeerStore.getState().read()
          if (repeat && isListed(id)) landed.current = true
          throw e
        }
      },
      'add',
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
      setRefusal(noticeOfFailure(result))
      setPhase('form')
      return
    }
    if ('failed' in result) {
      const listed = isListed(id)
      setRefusal(listed ? undefined : result.failed)
      if (listed && repeat) setAlreadyAdded(id)
      setPhase('form')
      return
    }
    const entry = entryOf(result.ok)
    if (!pcsMayLink(latest.current)) {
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
        landed.current = false
        setRefusal(undefined)
        setPhase('retrying')
        return peerCall('redial', () => runAsHuman('peers.redial', { id: pc.id }))
      },
      'retry',
    )
    if ('busy' in result || !mounted.current) return
    if ('ok' in result) {
      setRound(n => n + 1)
      setPhase('connecting')
      return
    }
    setRefusal(noticeOfFailure(result))
    setPhase('noResponse')
  }

  const cancel = async () => {
    const pc = addedNow.current
    if (pc === null || pc.entry === null) return
    const entry = pc.entry
    const result = await wait.run(
      async () => {
        landed.current = false
        setRefusal(undefined)
        setPhase('cancelling')
        try {
          return await peerCall('addCancel', () => runAsHuman('peers.remove', { id: pc.id, entry }))
        } catch (e) {
          const now = isNotFound(e) ? await stateNow() : null
          if (now === null || !listLacks(now, pc.id)) throw e
          return undefined
        }
      },
      'cancel',
    )
    if ('busy' in result || !mounted.current) return
    if ('ok' in result) {
      if ((result.ok as { saved?: unknown } | null)?.saved !== false) {
        onClose()
        return
      }
      setOutcome('removeNotSaved')
    } else {
      setRefusal(noticeOfFailure(result))
      // [Cancel adding] and [Close] on again, nothing inferred (head).
      if ('noAnswer' in result) return
      setOutcome('staysListed')
    }
    setPhase('ended')
  }

  const dismissible =
    !wait.waiting && (phase === 'form' || phase === 'noResponse' || phase === 'cancelling' || phase === 'down' || phase === 'ended')
  const adding = phase === 'adding'
  const close = (label: string) => (
    <Button testId="pc-add-close" onClick={onClose}>
      {label}
    </Button>
  )
  // Not the reason while the page is blocked, and not known while the daemon is not reached.
  const whyNot = !paused && (
    <div role="alert" data-testid="pc-add-not-linking">
      <NotLinkingText state={state} />
    </div>
  )
  /** What the dialog is now: its title, what is under it and its buttons. */
  const screen = (): { title: ReactNode; body: ReactNode; actions: ReactNode } => {
    if (phase === 'form' || adding) {
      return {
        title: t('pcLink.addPc'),
        body: (
          <>
            <p>{t('pcLink.idHint')}</p>
            <TextArea
              ref={idField}
              testId="pc-add-id"
              label={t('pcLink.id')}
              mono
              spellCheck={false}
              readOnly={adding}
              value={idText}
              error={!adding && (idError ?? refusedIn('id'))}
              onChange={e => {
                setIdText(idShown(e.target.value))
                setRefusal(undefined)
              }}
            />
            <TextField
              testId="pc-add-name"
              label={t('pcLink.name')}
              help={refusedIn('name') === null && <Sentence text={t('pcLink.nameHelp', { name: '{name}' })} values={{ name: shownName }} />}
              readOnly={adding}
              value={nameText}
              placeholder={parsed !== null ? parsed.slice(-8) : undefined}
              error={!adding && (nameError !== null ? t(nameError) : refusedIn('name'))}
              onChange={e => {
                setNameText(e.target.value)
                setRefusal(undefined)
              }}
            />
            {/* Always there (ui-rules R37); without External direct it is unavailable and says why. */}
            <TextField
              testId="pc-add-address"
              label={t('pcLink.addressOptional')}
              help={refusedIn('address') === null && (direct ? t('pcLink.addressHelp') : t('pcLink.addressOff'))}
              error={refusedIn('address')}
              disabled={!direct}
              readOnly={adding}
              value={addressText}
              onChange={e => {
                setAddressText(e.target.value)
                setRefusal(undefined)
              }}
            />
            {!up && whyNot}
          </>
        ),
        actions: (
          <>
            {close(adding || unanswered.current !== null ? t('pcLink.close') : t('peers.cancel'))}
            <SendButton
              kind="main"
              testId="pc-add-submit"
              wait={wait}
              tag="add"
              disabled={adding || blocked || parsed === null || idError !== null || nameError !== null}
              label={t('pcLink.add')}
              busyLabel={t('pcLink.adding')}
              onClick={() => void add()}
            />
          </>
        ),
      }
    }
    if (phase === 'connecting' || phase === 'cancelling') {
      return {
        title: (
          <span data-testid="pc-add-connecting">
            <Sentence text={t('pcLink.connectingTitle', { name: '{name}' })} values={{ name: shownName }} />
          </span>
        ),
        body: (
          <>
            <p>
              <Sentence text={t('pcLink.connectingBody', { name: '{name}' })} values={{ name: shownName }} />
            </p>
            {phase === 'connecting' && <Spinner size={20} />}
          </>
        ),
        actions: (
          <>
            {added?.entry != null && (
              <SendButton
                testId="pc-add-cancel"
                wait={wait}
                tag="cancel"
                label={t('pcLink.cancelAdd')}
                busyLabel={t('pcLink.cancelling')}
                disabled={blocked}
                onClick={() => void cancel()}
              />
            )}
            {close(t('pcLink.close'))}
          </>
        ),
      }
    }
    if (phase === 'noResponse' || phase === 'retrying') {
      return {
        title: <Sentence text={t('pcLink.noResponseTitle', { name: '{name}' })} values={{ name: shownName }} />,
        body: (
          <p role="alert" data-testid="pc-add-no-response">
            {t('pcLink.noResponse')}
          </p>
        ),
        actions: (
          <>
            {close(t('pcLink.close'))}
            <SendButton
              kind="main"
              testId="pc-add-retry"
              wait={wait}
              tag="retry"
              label={t('pcLink.tryAgain')}
              busyLabel={t('pcLink.retrying')}
              disabled={blocked}
              onClick={() => void retry()}
            />
          </>
        ),
      }
    }
    return {
      title: t('pcLink.addPc'),
      body: phase === 'down' && whyNot,
      actions: close(t('pcLink.close')),
    }
  }
  const { title, body, actions } = screen()
  // ADR-0547: each of these takes the place of the one before, buttons included — its first second is held, so a press aimed at the old
  //   button (the second click on [Add], a [Close] that has just moved) does not land on the new one, and the focus starts on the box.
  const question = phase === 'form' || adding ? 'form' : phase === 'connecting' || phase === 'cancelling' ? 'waiting' : phase === 'noResponse' || phase === 'retrying' ? 'noResponse' : 'ended'

  return (
    <Dialog
      testId="pc-add-overlay"
      title={title}
      actions={actions}
      maxWidth={440}
      boxRef={modalBox}
      questionKey={question}
      onTopAgain={() => lead()}
      onEscape={() => {
        if (dismissible) onClose()
      }}
      onBack={dismissible ? onClose : 'must-answer'}
    >
      {body}
      <DialogLine notice={refused !== null && question === 'form' ? undefined : refusal} />
      {outcome !== null && (
        <p role="alert" data-testid="pc-add-outcome">
          {t(OUTCOME_KEY[outcome])}
        </p>
      )}
    </Dialog>
  )
}

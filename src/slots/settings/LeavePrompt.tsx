// ADR-0512: the in-page leave prompt — what `confirmLeave` (`leaveCheck.ts`) shows while a person's leave is asked: "Save changes?"
//   with [Save] [Discard] [Cancel] on the shared modal, the focus on [Cancel]; Esc is Cancel,
//   a backdrop press does nothing (`Modal`). One per window (`WindowLayout`). [Discard] only lets the action run — the drafts
//   go with the panel.
// ★It first waits for the runs open in the panels being left★ ("Saving changes…", only [Cancel]) and then asks only if edits remain.
// ★[Save] checks before it sends★: two panels holding different values for one field send nothing; otherwise each panel saves the patch
//   the check read, one after another, and the action runs once all succeed. [Cancel] stops the saves not yet sent; a sent one ends on
//   its card.
// ★What it shows now is its question★ (`questionKey`, ADR-0547): the question after the wait and the conflict come in place of what the person was
//   looking at, so each is held for its first second — a press meant for the one before must not answer it unread.
// ★A leave that stops★ (a refused or unanswered run it waited for, or save it sent): the prompt stays with the first failure — panel
//   order, then admission order — and only [Cancel]; the layout tab holding that panel becomes active.
// ★On close the focus returns to the leave control★ that held it when the leave was asked, as `PcDialogHost` does.
// ★A registration that goes or is replaced while the leave can still go on closes the prompt as Cancel★, so the action never runs on
//   slot ids resolved before the change. A stopped prompt stays: no leave can follow from it, and its text may be the only place the
//   outcome shows.

import { useEffect, useId, useRef, useState, useSyncExternalStore } from 'react'

import { useDaemonWait, WaitLabel, WaitSpinner, type RunResult } from '../../components/ui/daemonWait'
import { Modal } from '../../components/ui/Modal'
import { mayTakeFocus } from '../../components/ui/modalStack'
import { t } from '../../i18n'
import { useLanguage } from '../../i18n/react'
import { tabSlotIds, useViewStore } from '../../store/viewStore'
import { askedLeave, registrationOf, subscribeLeave, type AskedLeave, type CardPatch } from './leaveCheck'
import { CARD_KEYS, cardFieldLabel, type CardKey } from './pcLink/cardFields'
import { PlainButton } from './pcLink/dialogParts'
import { Btn, muted, RunLine } from './pcLink/peerUi'

/**
 * Draws the leave `confirmLeave` is asking in this window, if any. `label` = this window's label. When the prompt closes the focus goes
 * back to what held it when the leave was asked (the leave control), if that may take it (`mayTakeFocus`).
 */
export default function LeavePrompt({ label }: { label: string }) {
  const leave = useSyncExternalStore(subscribeLeave, askedLeave)
  const shown = useRef<AskedLeave | null>(null)
  const returnTo = useRef<Element | null>(null)
  if (shown.current !== leave) {
    // Read in render, before the prompt's modal layer makes the opener inert (and drops its focus).
    if (shown.current === null && leave !== null) returnTo.current = document.activeElement
    shown.current = leave
  }
  const open = leave !== null
  useEffect(() => {
    if (open) return
    const el = returnTo.current
    returnTo.current = null
    if (mayTakeFocus(el)) el.focus()
  }, [open])
  return leave === null ? null : <Prompt key={leave.id} leave={leave} label={label} />
}

type Phase =
  | { kind: 'waiting' }
  | { kind: 'ask' }
  | { kind: 'conflict'; fields: CardKey[] }
  /** `result` = the first failure, kept as data and worded at render ([`RunLine`], ADR-0373). */
  | { kind: 'stopped'; result: RunResult; more: number }

/** The fields two of `patches` hold different values for, in card order. */
function conflicts(patches: CardPatch[]): CardKey[] {
  return CARD_KEYS.filter(key => {
    const values = patches.filter(patch => key in patch).map(patch => patch[key])
    return values.some(value => value !== values[0])
  })
}

/** Makes the layout tab of window `label` holding `slotId` the active one. */
function showTabOf(label: string, slotId: string): void {
  const { windows, switchTab } = useViewStore.getState()
  const win = windows[label]
  const tab = win?.tabs.find(tab => tabSlotIds(tab.id).includes(slotId))
  if (win !== undefined && tab !== undefined && tab.id !== win.active) {
    void switchTab(label, tab.id).catch(e => console.error('[LeavePrompt] switchTab', e))
  }
}

function Prompt({ leave, label }: { leave: AskedLeave; label: string }) {
  // Re-render on a language switch — every text here is made at render (ADR-0373).
  useLanguage()
  const titleId = useId()
  const bodyId = useId()
  const cancelButton = useRef<HTMLButtonElement>(null)
  const [phase, setPhase] = useState<Phase>(() =>
    leave.entries.some(entry => entry.runs.length > 0) ? { kind: 'waiting' } : { kind: 'ask' },
  )
  const stopped = useRef(false)
  stopped.current = phase.kind === 'stopped'
  // A stop is an outcome with one way out, not a question.
  const question = useRef(phase.kind)
  if (phase.kind !== 'stopped') question.current = phase.kind
  // The prompt's own sends — [Save] and [Discard] off at once, "Saving…" after 1 s. Not under a panel's wait scope.
  const wait = useDaemonWait()
  const stop = (failures: { slotId: string; result: RunResult }[]) => {
    setPhase({ kind: 'stopped', result: failures[0].result, more: failures.length - 1 })
    showTabOf(label, failures[0].slotId)
  }

  useEffect(() => {
    const check = () => {
      if (!stopped.current && leave.entries.some(entry => registrationOf(entry.slotId) !== entry.reg)) leave.settle(false)
    }
    // A change between `confirmLeave` and this mount counts too.
    check()
    return subscribeLeave(check)
  }, [leave])

  useEffect(() => {
    if (phase.kind !== 'waiting') return
    let current = true
    const runs = leave.entries.flatMap(entry => entry.runs.map(run => run.then(result => ({ slotId: entry.slotId, result }))))
    // The runs resolve, never reject (`WaitScope`): the leave stops only after every one has settled.
    void Promise.all(runs).then(settled => {
      if (!current || askedLeave() !== leave) return
      const failures = settled.filter(run => run.result.outcome !== 'ok')
      if (failures.length > 0) stop(failures)
      else if (leave.entries.some(entry => entry.reg.hasPendingEdits())) setPhase({ kind: 'ask' })
      else leave.settle(true)
    })
    return () => {
      current = false
    }
  }, []) // eslint-disable-line react-hooks/exhaustive-deps -- the wait runs once, for the runs the leave read

  useEffect(() => {
    if (phase.kind === 'stopped') cancelButton.current?.focus()
  }, [phase.kind])

  const dirty = leave.entries.filter(entry => entry.reg.hasPendingEdits())
  const asking = phase.kind === 'ask' || phase.kind === 'conflict'

  const save = () => {
    const sends = dirty.map(entry => ({ entry, patch: entry.reg.patch() }))
    const conflicting = conflicts(sends.map(send => send.patch))
    if (conflicting.length > 0) {
      setPhase({ kind: 'conflict', fields: conflicting })
      return
    }
    void wait.run(async () => {
      for (const { entry, patch } of sends) {
        const result = await entry.reg.save(patch)
        // Closed meanwhile (Cancel, or a registration gone or replaced) — the saves not sent yet are not sent.
        if (askedLeave() !== leave) return
        if (result.outcome !== 'ok') {
          stop([{ slotId: entry.slotId, result }])
          return
        }
      }
      leave.settle(true)
    })
  }
  const cancel = () => leave.settle(false)

  let body
  if (phase.kind === 'waiting') {
    body = (
      <p id={bodyId} role="status" data-testid="leave-prompt-waiting" style={{ margin: '0 0 12px', display: 'flex', alignItems: 'center', gap: 6 }}>
        <WaitSpinner />
        {t('pcLink.savingChanges')}
      </p>
    )
  } else if (phase.kind === 'stopped') {
    body = (
      <div id={bodyId} role="alert" data-testid="leave-prompt-error" style={{ margin: '0 0 12px' }}>
        <p style={{ margin: 0 }}>
          <RunLine result={phase.result} />
        </p>
        {phase.more > 0 && <p style={{ ...muted, margin: '4px 0 0' }}>{t('pcLink.andMore', { count: String(phase.more) })}</p>}
      </div>
    )
  } else {
    const field =
      phase.kind === 'conflict'
        ? cardFieldLabel(phase.fields[0]) + (phase.fields.length > 1 ? ` ${t('pcLink.andMore', { count: String(phase.fields.length - 1) })}` : '')
        : null
    body = (
      <div id={bodyId} style={{ margin: '0 0 12px' }}>
        <p style={{ margin: 0 }}>{t('pcLink.leaveBody')}</p>
        {field !== null && (
          <p role="alert" data-testid="leave-prompt-conflict" style={{ margin: '8px 0 0' }}>
            {t('pcLink.leaveConflict', { field })}
          </p>
        )}
      </div>
    )
  }

  return (
    <Modal
      testId="leave-prompt-overlay"
      role="alertdialog"
      labelledBy={titleId}
      describedBy={bodyId}
      questionKey={question.current}
      initialFocus={cancelButton}
      onEscape={cancel}
    >
      <h2 id={titleId} style={{ fontSize: 13, margin: '0 0 8px' }}>
        {t('pcLink.leaveTitle')}
      </h2>
      {body}
      <div style={{ display: 'flex', flexWrap: 'wrap', justifyContent: 'flex-end', gap: 6 }}>
        <Btn testId="leave-prompt-save" off={phase.kind !== 'ask' || wait.waiting} onClick={save}>
          <WaitLabel wait={wait} label={t('peers.save')} busyLabel={t('pcLink.saving')} />
        </Btn>
        <Btn testId="leave-prompt-discard" off={!asking || wait.waiting} onClick={() => leave.settle(true)}>
          {t('pcLink.discard')}
        </Btn>
        <PlainButton buttonRef={cancelButton} testId="leave-prompt-cancel" onClick={cancel}>
          {t('peers.cancel')}
        </PlainButton>
      </div>
    </Modal>
  )
}

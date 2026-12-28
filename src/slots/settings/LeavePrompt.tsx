// ADR-0512 · ADR-0548 decision 4: the in-page leave prompt — what `confirmLeave` (`leaveCheck.ts`) shows while a person's leave is asked, on the
//   shared dialog. One per window (`WindowLayout`).
// ★It first waits for the runs open in the panels being left★ ("Saving changes…", only [Cancel]). All landed and no typed value left over → the
//   action runs, nothing is asked.
// ★It asks only over what did not land★, in Chrome's words for a page with unsent input: "Changes you made may not be saved", [Cancel] with the
//   focus · [Leave]. [Leave] lets the action run — a refused value goes with its panel. It shows the first failure (panel order, then
//   admission order) and makes the layout tab holding that panel active.
// ★What it shows now is its question★ (`questionKey`, ADR-0547): the question comes in place of the wait, so its first second is held — a press
//   meant for [Cancel] of the wait must not answer it unread.
// ★On close the focus returns to the leave control★ — or the text field — that held it when the leave was asked, as `PcDialogHost` does.
// ★A registration that goes or is replaced closes the prompt as Cancel★, so the action never runs on slot ids resolved before the change. While
//   a failure shows it stays, with [Leave] off: its text may be the only place the outcome shows.

import { useEffect, useRef, useState, useSyncExternalStore } from 'react'

import { Button } from '../../components/ui/Button'
import type { RunResult } from '../../components/ui/daemonWait'
import { Dialog } from '../../components/ui/Dialog'
import { mayTakeFocus } from '../../components/ui/modalStack'
import { Spinner } from '../../components/ui/Spinner'
import { t } from '../../i18n'
import { useLanguage } from '../../i18n/react'
import { tabSlotIds, useViewStore } from '../../store/viewStore'
import { askedLeave, registrationOf, subscribeLeave, type AskedLeave } from './leaveCheck'
import { RunLine } from './pcLink/peerUi'

/**
 * Draws the leave `confirmLeave` is asking in this window, if any. `label` = this window's label. When the prompt closes the focus goes
 * back to what held it when the leave was asked (the leave control, or the text field the leave blurred), if that may take it (`mayTakeFocus`).
 */
export default function LeavePrompt({ label }: { label: string }) {
  const leave = useSyncExternalStore(subscribeLeave, askedLeave)
  const shown = useRef<AskedLeave | null>(null)
  const returnTo = useRef<Element | null>(null)
  if (shown.current !== leave) {
    // Read in render, before the prompt's modal layer makes the opener inert (and drops its focus).
    if (shown.current === null && leave !== null) returnTo.current = leave.field ?? document.activeElement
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
  /** `failures` = the runs that did not land, kept as data and worded at render ([`RunLine`], ADR-0373). */
  | { kind: 'ask'; failures: RunResult[] }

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
  const cancelButton = useRef<HTMLButtonElement>(null)
  const [phase, setPhase] = useState<Phase>(() =>
    leave.entries.some(entry => entry.runs.length > 0) ? { kind: 'waiting' } : { kind: 'ask', failures: [] },
  )
  // A panel being left went or was replaced while a failure shows.
  const [gone, setGone] = useState(false)
  const showsFailure = useRef(false)
  showsFailure.current = phase.kind === 'ask' && phase.failures.length > 0

  useEffect(() => {
    const check = () => {
      if (!leave.entries.some(entry => registrationOf(entry.slotId) !== entry.reg)) return
      if (showsFailure.current) setGone(true)
      else leave.settle(false)
    }
    // A change between `confirmLeave` and this mount counts too.
    check()
    return subscribeLeave(check)
  }, [leave])

  useEffect(() => {
    if (phase.kind !== 'waiting') return
    let current = true
    const runs = leave.entries.flatMap(entry => entry.runs.map(run => run.then(result => ({ slotId: entry.slotId, result }))))
    // The runs resolve, never reject (`WaitScope`): the leave is decided only after every one has settled.
    void Promise.all(runs).then(settled => {
      if (!current || askedLeave() !== leave) return
      const failures = settled.filter(run => run.result.outcome !== 'ok')
      const dirty = leave.entries.find(entry => entry.reg.hasPendingEdits())
      const at = failures[0]?.slotId ?? dirty?.slotId
      if (at === undefined) {
        leave.settle(true)
        return
      }
      setPhase({ kind: 'ask', failures: failures.map(run => run.result) })
      showTabOf(label, at)
    })
    return () => {
      current = false
    }
  }, []) // eslint-disable-line react-hooks/exhaustive-deps -- the wait runs once, for the runs the leave read

  const cancel = () => leave.settle(false)
  const waiting = phase.kind === 'waiting'
  return (
    <Dialog
      testId="leave-prompt-overlay"
      role="alertdialog"
      questionKey={phase.kind}
      initialFocus={cancelButton}
      onEscape={cancel}
      onBack={cancel}
      title={
        waiting ? (
          <span role="status" data-testid="leave-prompt-waiting" className="inline-flex items-center gap-2">
            <Spinner />
            {t('pcLink.savingChanges')}
          </span>
        ) : (
          t('pcLink.leaveTitle')
        )
      }
      actions={
        <>
          <Button ref={cancelButton} testId="leave-prompt-cancel" onClick={cancel}>
            {t('peers.cancel')}
          </Button>
          {!waiting && (
            <Button kind="main" testId="leave-prompt-leave" disabled={gone} onClick={() => leave.settle(true)}>
              {t('pcLink.leave')}
            </Button>
          )}
        </>
      }
    >
      {phase.kind === 'ask' && (
        <>
          <p>{t('pcLink.leaveBody')}</p>
          {phase.failures.length > 0 && (
            <div role="alert" data-testid="leave-prompt-error">
              <p>
                <RunLine result={phase.failures[0]} />
              </p>
              {phase.failures.length > 1 && <p>{t('pcLink.andMore', { count: String(phase.failures.length - 1) })}</p>}
            </div>
          )}
        </>
      )}
    </Dialog>
  )
}

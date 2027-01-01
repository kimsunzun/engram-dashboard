// ADR-0512 · ADR-0548 decision 4: the in-page leave prompt — what `confirmLeave` (`leaveCheck.ts`) shows while a person's leave is asked, on the
//   shared dialog. One per window (`WindowLayout`).
// ★It first waits for the runs open in the panels being left★ ("Saving changes…", only [Cancel]). All landed and no typed value left over → the
//   action runs, nothing is asked.
// ★It asks only over what did not land★, in Chrome's words for a page with unsent input: "Changes you made may not be saved", [Cancel] with the
//   focus · [Leave]. [Leave] lets the action run — a refused value goes with its panel. It says what came of the first run that did not land (panel order,
//   then admission order) in one of the app's two sentences — the popup does not (`leaveTakes`) — and makes the layout tab holding that panel active.
// ★Closed during the wait★, what had come by then is said in the popup (`AskedLeave.settle`).
// ★What it shows now is its question★ (`questionKey`, ADR-0547): the question comes in place of the wait, so its first second is held — a press
//   meant for [Cancel] of the wait must not answer it unread.
// ★On close the focus returns to the leave control★ — or the text field — that held it when the leave was asked.
// ★A registration that goes or is replaced closes the prompt as Cancel★, so the action never runs on slot ids resolved before the change. While
//   a failure shows it stays, with [Leave] off: its text may be the only place the outcome shows.

import { useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from 'react'

import { Button } from '../../components/ui/Button'
import { FAILURE_WORDS } from '../../components/ui/daemonWait'
import { Dialog } from '../../components/ui/Dialog'
import { Spinner } from '../../components/ui/Spinner'
import { useDialogReturn } from '../../components/ui/useDialogReturn'
import { t } from '../../i18n'
import { useLanguage } from '../../i18n/react'
import { tabSlotIds, useViewStore } from '../../store/viewStore'
import { askedLeave, registrationOf, subscribeLeave, type AskedLeave } from './leaveCheck'

/** Draws the leave `confirmLeave` is asking in this window, if any. `label` = this window's label. */
export default function LeavePrompt({ label }: { label: string }) {
  const leave = useSyncExternalStore(subscribeLeave, askedLeave)
  // The text field the leave blurred: what has the focus as the prompt opens is not it any more.
  useDialogReturn(leave !== null, { opener: leave?.field })
  return leave === null ? null : <Prompt key={leave.id} leave={leave} label={label} />
}

type Phase =
  | { kind: 'waiting' }
  /** `failures` = how the runs ended that did not land, worded at render (ADR-0373). */
  | { kind: 'ask'; failures: (keyof typeof FAILURE_WORDS)[] }

/** Makes the layout tab of window `label` holding `slotId` the active one, with every slot of it shown — a settings slot never fills its tab (ADR-0574). */
function showTabOf(label: string, slotId: string): void {
  const { windows, switchTab, collapseSlot } = useViewStore.getState()
  const win = windows[label]
  const tab = win?.tabs.find(tab => tabSlotIds(tab.id).includes(slotId))
  if (win === undefined || tab === undefined) return
  if (tab.id !== win.active) void switchTab(label, tab.id).catch(e => console.error('[LeavePrompt] switchTab', e))
  void collapseSlot(tab.id).catch(e => console.error('[LeavePrompt] collapseSlot', e))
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
    const runs = leave.entries.flatMap(entry => entry.runs.map(run => run.then(outcome => ({ slotId: entry.slotId, outcome }))))
    // The runs resolve, never reject (`WaitScope`): the leave is decided only after every one has settled.
    void Promise.all(runs).then(settled => {
      if (!current || askedLeave() !== leave) return
      const failures = settled.flatMap(({ slotId, outcome }) => (outcome === 'ok' ? [] : [{ slotId, outcome }]))
      const dirty = leave.entries.find(entry => entry.reg.hasPendingEdits())
      const at = failures[0]?.slotId ?? dirty?.slotId
      if (at === undefined) {
        leave.settle(true)
        return
      }
      setPhase({ kind: 'ask', failures: failures.map(run => run.outcome) })
      showTabOf(label, at)
    })
    return () => {
      current = false
    }
  }, []) // eslint-disable-line react-hooks/exhaustive-deps -- the wait runs once, for the runs the leave read

  // Not as the phase is set: a leave that ends before the question is drawn has shown nothing.
  useLayoutEffect(() => {
    if (phase.kind === 'ask') leave.told()
  }, [phase, leave])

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
              <p>{t(FAILURE_WORDS[phase.failures[0]])}</p>
              {phase.failures.length > 1 && <p>{t('pcLink.andMore', { count: String(phase.failures.length - 1) })}</p>}
            </div>
          )}
        </>
      )}
    </Dialog>
  )
}

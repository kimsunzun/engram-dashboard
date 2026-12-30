// ADR-0548: a component's hold on its control's `SettingSender` (`settingSender.ts` — the send rules are there). Each hook is one lock group
//   (`useDaemonWait`), so its send shows, and a leave of the panel around it (`SettingsPanelHost`) waits for it and sends what is typed.
// ADR-0598: ★a send that did not land is said by this hook★, once, in a band of the window (`settingFailures.ts`) — but for a typed value, whose field says it,
//   and what the caller's row says itself ([`SettingSendOptions.saidInRow`]).
//   - The band comes from the sender's `problem`, so after no answer the state was read again first; it goes when the problem ends (saved, a newer value, a
//     block of the page) and stays when the panel goes.
//   - While a leave is asked it waits: the failure the prompt says gets none, any other one comes when the prompt closes.

import { createElement, useLayoutEffect, useReducer, useRef, useState } from 'react'

import { useDaemonWait, type RunLabels } from '../../components/ui/daemonWait'
import { askedLeave, subscribeLeave } from './leaveCheck'
import { clearSettingFailure, reportSettingFailure, type BandSetting } from './settingFailures'
import { SettingFailureText } from './SettingFailureText'
import { SettingSender, type Host, type SettingFields, type SettingProblem } from './settingSender'
import { useLeaveControl } from './SettingsPanelHost'

export interface SettingSendOptions<F extends SettingFields>
  extends Pick<Host<F>, 'saved' | 'send' | 'reread'>,
    Partial<Pick<Host<F>, 'typed' | 'word' | 'refuses' | 'off'>>,
    // The lines a leave and the band show when a send of this control did not land.
    Pick<RunLabels, 'noAnswerLabel' | 'failureLine'> {
  /** The setting, for the band. */
  setting: BandSetting
  /** The control's row says this problem itself, since it is about something else than a failed save. Default: none. */
  saidInRow?: (problem: SettingProblem) => boolean
  /** What `saved` was read from: a new object is a new state of the daemon, also when `saved` is the same. */
  source: unknown
}

export interface SettingSend<F extends SettingFields>
  extends Pick<SettingSender<F>, 'shown' | 'type' | 'commit' | 'set' | 'sending' | 'idle' | 'landed' | 'pending' | 'problem' | 'dismissProblem'> {
  /** A send is open. */
  waiting: boolean
  /** It has been open long enough to say so. */
  showing: boolean
}

export function useSettingSend<F extends SettingFields>(options: SettingSendOptions<F>): SettingSend<F> {
  const wait = useDaemonWait()
  const [, render] = useReducer((n: number) => n + 1, 0)
  const { typed = [], word = (_field, value) => value, refuses = () => false, off = false } = options
  const said = useRef<SettingProblem | null>(null)
  const onSaid = () => {
    said.current = sender.problem
  }
  const send: Host<F>['send'] = (patch, superseded) => {
    // Not for a typed value alone: the band is about the others.
    if (Object.keys(patch).some(field => !typed.includes(field))) clearSettingFailure(options.setting.id)
    return options.send(patch, superseded)
  }
  const host: Host<F> = {
    ...options,
    send,
    typed,
    word,
    refuses,
    off,
    run: action => wait.run(action, undefined, { noAnswerLabel: options.noAnswerLabel, failureLine: options.failureLine, onSaid }),
  }
  const latest = useRef(host)
  latest.current = host
  const [sender] = useState(() => new SettingSender<F>(() => latest.current, render))
  useLeaveControl(sender)
  useLayoutEffect(() => {
    if (off) sender.drop()
  }, [sender, off])
  // Before paint: a confirmed value never shows for a frame over the newer state.
  useLayoutEffect(() => sender.savedChanged(), [sender, options.source])
  const { problem } = sender
  const band = useRef<(() => void) | null>(null)
  useLayoutEffect(() => {
    band.current?.()
    band.current = null
    if (problem === null || problem.fields.some(field => typed.includes(field)) || options.saidInRow?.(problem)) return
    const { setting, noAnswerLabel, failureLine } = options
    const show = () => {
      if (askedLeave() !== null) return
      stop()
      if (said.current === problem || sender.problem !== problem) return
      const words = () => createElement(SettingFailureText, { name: setting.name(), problem, labels: { noAnswerLabel, failureLine } })
      band.current = reportSettingFailure({ setting, noAnswer: problem.refusal === undefined, words })
    }
    const stop = subscribeLeave(show)
    show()
    return stop
  }, [problem]) // eslint-disable-line react-hooks/exhaustive-deps -- one band per failure
  return {
    shown: field => sender.shown(field),
    type: (field, value) => sender.type(field, value),
    commit: again => sender.commit(again),
    set: values => sender.set(values),
    sending: () => sender.sending(),
    idle: () => sender.idle(),
    landed: field => sender.landed(field),
    pending: () => sender.pending(),
    // Read as it is now, not as it was at this render: a send that waited asks for it.
    get problem() {
      return sender.problem
    },
    dismissProblem: () => sender.dismissProblem(),
    waiting: wait.waiting,
    showing: wait.showing,
  }
}

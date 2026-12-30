// ADR-0548: a component's hold on its control's `SettingSender` (`settingSender.ts` — the send rules are there). Each hook is one lock group
//   (`useDaemonWait`), so its send shows, and a leave of the panel around it (`SettingsPanelHost`) waits for it and sends what is typed.

import { useLayoutEffect, useReducer, useRef, useState } from 'react'

import { useDaemonWait, type RunLabels } from '../../components/ui/daemonWait'
import { SettingSender, type Host, type SettingFields } from './settingSender'
import { useLeaveControl } from './SettingsPanelHost'

export interface SettingSendOptions<F extends SettingFields>
  extends Pick<Host<F>, 'saved' | 'send' | 'reread'>,
    Partial<Pick<Host<F>, 'typed' | 'word' | 'refuses' | 'off'>>,
    // The lines a leave shows when a send of this control did not land.
    Pick<RunLabels, 'noAnswerLabel' | 'failureLine'> {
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
  const host: Host<F> = {
    ...options,
    typed,
    word,
    refuses,
    off,
    run: action => wait.run(action, undefined, { noAnswerLabel: options.noAnswerLabel, failureLine: options.failureLine }),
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

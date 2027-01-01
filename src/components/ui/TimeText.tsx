// ADR-0608: shows a time in words (`timeWords`) and draws itself anew when they change. Text only — its look is the caller's.

import type { ReactNode } from 'react'

import { timeWords, untilNextWords, type Time } from '../../lib/timeWords'
import { useNow } from './useNow'

type Props = Time & {
  /** `at` is a `performance.now()` reading, not Unix time: a change of the PC's clock does not move the words. */
  steady?: boolean
  /** What to draw with the words, where they are part of a sentence or an attribute. */
  children?: (words: string) => ReactNode
}

export function TimeText({ steady, children, ...time }: Props) {
  const words = timeWords(time, useNow(now => untilNextWords(time, now), steady))
  return <>{children ? children(words) : words}</>
}

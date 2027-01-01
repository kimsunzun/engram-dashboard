// ADR-0607 decision 5 · ui-rules R63: what this window has to tell in passing. One queue per window (each window runs its own module graph), so a notice
//   shows in the window of the press it is about. Drawn by `NoticeStack.tsx`; this module holds no UI, so that what raises a notice does not load it.
// ★The same words show once★: raised again they count their full time anew, in the place they have. The words are a key, worded when drawn (ADR-0373).

import { create } from 'zustand'

import type { PlainKey } from '../../i18n'
import type { NoticeSeverity } from './PassingNotice'

export interface RaisedNotice {
  severity: NoticeSeverity
  words: PlainKey
  /** Rises with every raise of the same words. */
  revision: number
}

/** The notices raised and not gone yet, oldest first. */
export const useNoticeQueue = create<{ notices: readonly RaisedNotice[] }>(() => ({ notices: [] }))

export function raiseNotice(severity: NoticeSeverity, words: PlainKey): void {
  useNoticeQueue.setState(({ notices }) => {
    const standing = notices.find(notice => notice.words === words)
    if (standing === undefined) return { notices: [...notices, { severity, words, revision: 0 }] }
    return { notices: notices.map(notice => (notice === standing ? { severity, words, revision: standing.revision + 1 } : notice)) }
  })
}

/** Takes the notice off: closed, or its time is over. */
export function dropNotice(words: PlainKey): void {
  useNoticeQueue.setState(({ notices }) => ({ notices: notices.filter(notice => notice.words !== words) }))
}

// What a copy came to, for the control that asked for it: said for a moment, a failure as long as a success, then the control is itself again.

import { useCallback, useEffect, useState } from 'react'

import { copyText } from '../../lib/copyText'

/** How long a control says what a copy came to. */
const RESULT_MS = 1500

export interface CopyResult {
  /** `null` = nothing to say. */
  result: 'copied' | 'failed' | null
  copy: (text: string) => void
}

/** `tag` = the log tag of a failure (`copyText`). */
export function useCopyResult(tag: string): CopyResult {
  // An object per copy, so that a second press shows its result for the whole time.
  const [last, setLast] = useState<{ ok: boolean } | null>(null)
  useEffect(() => {
    if (last === null) return
    const timer = setTimeout(() => setLast(null), RESULT_MS)
    return () => clearTimeout(timer)
  }, [last])
  const copy = useCallback((text: string) => void copyText(text, tag).then(ok => setLast({ ok })), [tag])
  return { result: last === null ? null : last.ok ? 'copied' : 'failed', copy }
}

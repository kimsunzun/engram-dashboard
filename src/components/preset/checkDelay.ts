// The rest a preset check waits for before it asks: the draft's `preset.check` (`PresetEditor`) and ⇐'s candidates check
//   (`usePresetAdding`) ask once the value has stayed the same that long (ADR-0524 d5 — ⇐ is debounced like the draft check).

import { useEffect, useState } from 'react'

/** How long the draft, or ⇐'s source and lists, rest before `preset.check` judges them. */
export const PRESET_CHECK_DELAY_MS = 300

/** `value` once it has stayed the same for `ms`; `null` passes at once (no stale value waits behind it). */
export function useDebounced<T>(value: T | null, ms: number): T | null {
  const [settled, setSettled] = useState(value)
  useEffect(() => {
    if (value === null) {
      setSettled(null)
      return
    }
    const id = setTimeout(() => setSettled(value), ms)
    return () => clearTimeout(id)
  }, [value, ms])
  return value === null ? null : settled
}

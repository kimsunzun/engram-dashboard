// The plain terminals of the daemon that no slot of this device shows: what "Open terminals…" offers on the PC. A page knows the tabs of its own window only, so
//   the shell is asked which ones are shown. A phone offers every open one (`useOfferedTerminals`).
// ADR-0603

import { useEffect, useState } from 'react'

import type { TerminalInfo } from '../../api/types'
import { isPhone } from '../../device/phone'
import { useTerminalStore } from '../../store/terminalStore'
import { useViewStore } from '../../store/viewStore'

/** In the order they were opened; `null` = not known yet. `off` = nobody reads them, so the shell is not asked. */
export function useUnshownTerminals(off = false): TerminalInfo[] | null {
  const terminals = useTerminalStore(s => s.terminals)
  const none = off || terminals.length === 0
  const [shown, setShown] = useState<ReadonlySet<string> | null>(null)
  useEffect(() => {
    if (none) return
    let current = true
    useViewStore
      .getState()
      .shownTerminals()
      .then(
        ids => {
          if (current) setShown(new Set(ids))
        },
        (e: unknown) => console.warn('[unshownTerminals] shown_terminals failed:', e),
      )
    return () => {
      current = false
    }
  }, [none, terminals])
  if (none) return []
  return shown === null ? null : terminals.filter(({ id }) => !shown.has(id))
}

/** What the picker of open terminals lists on this device; `null` = not known yet. */
export function useOfferedTerminals(off: boolean): TerminalInfo[] | null {
  const phone = isPhone()
  const unshown = useUnshownTerminals(off || phone)
  const terminals = useTerminalStore(s => s.terminals)
  const loaded = useTerminalStore(s => s.loaded)
  if (!phone) return unshown
  return loaded ? terminals : null
}

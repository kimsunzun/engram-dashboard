// The agent tree's copy of `agent.rosterSummary`, read on mount and again on each re-fetch cause the library viewers hear
//   (ADR-0426: the library, agent list or profile list changed; the link came back; the window got focus). No periodic read.
//   A cause that comes while a read is in flight queues one more read after it, so the copy ends on the newest state.
//   A failed read is logged and the last copy stays (nobody waits on it — failure-reporting rule c) — not over to another daemon.
// ADR-0426 · ADR-0554

import { useCallback, useEffect, useRef, useState } from 'react'

import type { RosterSummaryRow } from '../../../crates/engram-dashboard-agent/bindings/RosterSummaryRow'
import { agentClient } from '../../api/clientFactory'
import { escapeControls } from '../../lib/launchText'
import { changeTriggers, windowFocusTrigger } from '../../slots/libraryTriggers'
import { useAgentStore } from '../../store/agentStore'

interface Answer {
  /** By agent id — empty until the first answer. */
  rows: ReadonlyMap<string, RosterSummaryRow>
  /** Which read `rows` answers, counted from 1; 0 = none yet. */
  read: number
}

export interface RosterSummary extends Answer {
  /** How many reads have begun by now. Only an answer with a greater `read` was asked for after this moment. */
  readsBegun: () => number
}

const NONE: Answer = { rows: new Map(), read: 0 }

export function useRosterSummary(): RosterSummary {
  const [answer, setAnswer] = useState(NONE)
  const begun = useRef(0)
  const readsBegun = useCallback(() => begun.current, [])
  const daemon = useAgentStore(s => s.daemon)
  useEffect(() => {
    setAnswer(NONE)
    let alive = true
    let reading = false
    let again = false
    const read = (): void => {
      if (reading) {
        again = true
        return
      }
      reading = true
      const mine = ++begun.current
      agentClient
        .busCommand('agent.rosterSummary', {})
        .then(ok => {
          // The daemon's answer is outside input — a shape this build cannot read fails the read like a refusal.
          if (!Array.isArray(ok?.agents)) throw new Error('the answer has no agents list')
          if (alive) setAnswer({ rows: new Map(ok.agents.map(row => [row.agent_id, row])), read: mine })
        })
        .catch((e: unknown) => {
          console.warn(`[agent.rosterSummary] read failed: ${escapeControls(e instanceof Error ? e.message : String(e))}`)
        })
        .finally(() => {
          reading = false
          if (again && alive) {
            again = false
            read()
          }
        })
    }
    read()
    const releases = [...changeTriggers(agentClient).map(trigger => trigger(read)), windowFocusTrigger(read)]
    return () => {
      alive = false
      for (const release of releases) release()
    }
  }, [daemon])
  return { ...answer, readsBegun }
}

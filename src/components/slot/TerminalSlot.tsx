// The terminal of an agent (claude, codex): the terminal itself is `TerminalView`; here is what depends on the agent — whether it can be used now, and the cover.

import { useState } from 'react'

import type { ViewPhase } from '../../api/agentClient'
import { SlotAbsenceCover } from './RuntimePanels'
import TerminalView from './TerminalView'
import { useAgentAbsence } from './useAgentAbsence'

interface TerminalSlotProps {
  /** Subscription key (ADR-0046) = slot id. */
  viewId: string
  agentId: string | null
}

export default function TerminalSlot({ viewId, agentId }: TerminalSlotProps) {
  // Taken as the subscription decided it, not re-derived from registry·connection state (one control surface — ADR-0046 §5).
  const [phase, setPhase] = useState<ViewPhase | null>(null)
  const { agent, gone, connected, unavailable } = useAgentAbsence(agentId, phase)
  return (
    <TerminalView
      viewId={viewId}
      id={agentId}
      owner="agent"
      listed={{ cols: agent?.cols ?? 0, rows: agent?.rows ?? 0 }}
      gone={gone}
      connected={connected}
      // ★Typing is off exactly while the cover is up★: the cover is pointer-events-none, so an xterm that kept focus keeps eating keys under it; off on exit alone, input would keep going out from a disconnected or subscription-dead slot behind a "gone" screen, and the failure is swallowed and seen as no response.
      typingOff={unavailable}
      powerShell={false}
      phase={phase}
      onPhase={setPhase}
      cover={unavailable && <SlotAbsenceCover agentId={agentId} connected={connected} phase={phase} />}
    />
  )
}

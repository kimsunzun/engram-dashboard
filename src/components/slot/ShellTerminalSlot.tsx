// A plain terminal (PowerShell, Command Prompt) in its slot: the terminal itself is `TerminalView`; here is where it stands, by the daemon's list of terminals
//   (`store/terminalStore.ts`).
// - It runs: typed into.
// - It ended with an error, or its shell could not be started: the screen stays as it was, the lines under it say so, and Enter starts it again. (One that ended
//   well is in the list no more, and the shell empties its slot.)
// - It waits for its first start (`Stored`), just opened or known from before the daemon was started again: this slot starts it when it is mounted, in a hidden tab
//   too. So nothing is started while no window is built, and two slots that start one terminal start it once, which the daemon sees to.
// - The daemon is away, or its output is: covered.
// ★On a PC every start goes through `startAtSlotSize`★ (`TerminalView.tsx`), so that the shell has the size of this slot from its first moment on. A phone has none to send; its first
//   start waits all the same, for a slot of the PC that shows the terminal too and knows one.
// Opening and closing one is no business of its slot (`openTerminalHere.ts`, `preset/draftClose.ts`).
// ADR-0603

import { useCallback, useEffect, useRef, useState } from 'react'

import type { ViewPhase } from '../../api/agentClient'
import { agentClient } from '../../api/clientFactory'
import type { ShellKind, TerminalInfo } from '../../api/types'
import { isPhone } from '../../device/phone'
import { t } from '../../i18n'
import { useLanguage } from '../../i18n/react'
import { useTerminalStore } from '../../store/terminalStore'
import { useDelayedFlag } from '../ui/useDelayedFlag'
import { SlotUnavailableVeil } from './SlotUnavailableVeil'
import type { TerminalNote } from './terminal/terminalNote'
import TerminalView, { type TerminalViewHandle } from './TerminalView'

type TerminalState = TerminalInfo['state']

/** A first start that is answered sooner shows no cover, or every open would flash one — as the agent tree's (`LAUNCH_CUE_DELAY_MS`). */
const START_COVER_DELAY_MS = 300

interface ShellTerminalSlotProps {
  /** Subscription key (ADR-0046) = slot id. */
  viewId: string
  terminalId: string
  shell: ShellKind
}

/** Tells one state from the next: a start that was refused belongs to the state it was made from. */
const stateKey = (state: TerminalState | undefined): string => (state === undefined ? '' : `${state.type}:${'epoch' in state ? state.epoch : ''}`)

/** As Windows Terminal writes it: the number as unsigned, and in hex, where a Windows error is looked up. */
function endLine(code: number | null): string {
  if (code === null) return t('terminal.ended')
  const unsigned = code >>> 0
  return t('terminal.endedWithCode', { code: String(unsigned), hex: `0x${unsigned.toString(16).padStart(8, '0')}` })
}

function noteOf(state: TerminalState | undefined, refusal: string | null): TerminalNote | null {
  const lines =
    state?.type === 'Ended' ? [endLine(state.code)] : state?.type === 'Failed' ? [state.reason] : []
  if (refusal !== null) lines.push(refusal)
  return lines.length === 0 ? null : { lines: [...lines, t('terminal.enterRestarts')], alone: state?.type !== 'Ended' }
}

export default function ShellTerminalSlot({ viewId, terminalId, shell }: ShellTerminalSlotProps) {
  useLanguage()
  const [phase, setPhase] = useState<ViewPhase | null>(null)
  const [connected, setConnected] = useState(() => agentClient.connectionState === 'connected')
  useEffect(() => agentClient.onConnectionStateChange(s => setConnected(s === 'connected')), [])
  const row = useTerminalStore(s => s.terminals.find(terminal => terminal.id === terminalId))
  const loaded = useTerminalStore(s => s.loaded)
  const state = row?.state
  const at = stateKey(state)
  const [refused, setRefused] = useState<{ at: string; why: string } | null>(null)
  const refusal = refused?.at === at ? refused.why : null

  const view = useRef<TerminalViewHandle>(null)
  const ended = state?.type === 'Ended' ? state.epoch : undefined
  const start = useCallback(() => {
    setRefused(null)
    agentClient.startTerminal(terminalId, ended).catch((e: unknown) => {
      console.warn('[ShellTerminalSlot] startTerminal failed:', e)
      setRefused({ at, why: e instanceof Error ? e.message : String(e) })
    })
  }, [terminalId, ended, at])

  const stored = state?.type === 'Stored'
  useEffect(() => {
    if (stored && connected) return view.current?.startAtSlotSize(start)
  }, [stored, connected, start])

  // Once a list came, one that is not in it is gone (ADR-0603); before that nothing is known, and the output is asked for.
  const gone = loaded && state?.type !== 'Running'
  const outputDown = phase === 'detached' || phase === 'error'
  const note = noteOf(state, refusal)
  const startLasts = useDelayedFlag(stored, START_COVER_DELAY_MS)
  const away = stored ? startLasts : gone || outputDown
  return (
    <TerminalView
      ref={view}
      viewId={viewId}
      id={terminalId}
      owner="terminal"
      listed={{ cols: row?.cols ?? 0, rows: row?.rows ?? 0 }}
      gone={gone}
      connected={connected}
      typingOff={gone || !connected || outputDown}
      powerShell={shell === 'PowerShell'}
      phase={phase}
      onPhase={setPhase}
      note={note}
      onKeysWhileOff={data => {
        if (data !== '\r' || note === null || !connected) return
        if (isPhone()) start()
        else view.current?.startAtSlotSize(start)
      }}
      cover={(!connected || (note === null && away)) && <SlotUnavailableVeil phase={phase} />}
    />
  )
}

//! DomSlot — plain-text DOM render slot for debugging/observation (§5 LLM-first control).
//!
//! ★Role★: draws the same output stream as TerminalSlot as a plain `<pre>` instead of a canvas — WebglAddon rasterizes terminal output, so `document.body.innerText`/CDP eval cannot read it.
//! ★The text is that of a real xterm, which is never opened★: it parses the bytes as TerminalSlot's does (`terminalOutput.ts`), and its buffer is read (`terminalBufferText.ts`). So this is what
//!   a terminal of the console's size shows: a full-screen program's current screen only, and as much history as the scrollback holds.
//! ★Known limit on a PC★: when another slot resizes the console while this view is open, the view is not told. Until its next replay it reads bytes of the new size at the old one, so lines can
//!   break or overwrite each other in the wrong place (`terminalOutput.ts` `listIsCurrent`).
//! ★Scope★: read-only observer. No input goes out (input goes via TerminalSlot/agentClient.writeStdin): nobody listens to this xterm's `onData`, so a program that asks its terminal something is
//!   answered by TerminalSlot alone. No size goes out either (ADR-0555 · ADR-0564).
//! ★backfill (ADR-0046)★: every mount/swap/remount gets the daemon ring in full via requestReplay through the per-view (slot) buffering→marker flush path.

import { useEffect, useRef, useState } from 'react'
import { Terminal } from '@xterm/xterm'

import type { ViewPhase } from '../../api/agentClient'
import { isPhone } from '../../device/phone'
import { TOUCH_SELECTS } from '../../device/presses'
import { ScrollArea } from '../ui/scroll-area'
import { SlotAbsenceCover } from './RuntimePanels'
import { terminalBufferText } from './terminalBufferText'
import { useTerminalOutput } from './terminalOutput'
import { useAgentAbsence } from './useAgentAbsence'
import { useScrollFollow } from './scrollFollow/useScrollFollow'
import { JumpToBottom } from './scrollFollow/JumpToBottom'

interface DomSlotProps {
  /** Subscription key (ADR-0046) = slot id. Two slots with the same agentId also get independent subscriptions and independent progress (bug B resolved). */
  viewId: string
  agentId: string
}

/** The text is drawn at most once in this time. A timer, not `requestAnimationFrame`: that stands still in a minimized window, whose text automation still reads. */
const FRAME_MS = 16

export default function DomSlot({ viewId, agentId }: DomSlotProps) {
  const [text, setText] = useState('')
  const follow = useScrollFollow(viewId)
  const [phase, setPhase] = useState<ViewPhase | null>(null)

  const { agent, connected, unavailable: agentUnavailable } = useAgentAbsence(agentId, phase)
  const listedCols = agent?.cols ?? 0
  const listedRows = agent?.rows ?? 0

  const terminalRef = useRef<Terminal | null>(null)
  useEffect(() => {
    // Without facts of the console (an older daemon) nothing else sizes it.
    const terminal = new Terminal(listedCols > 0 && listedRows > 0 ? { cols: listedCols, rows: listedRows } : {})
    terminalRef.current = terminal
    setText('')
    follow.pin() // ADR-0242: the history that arrives after clearing lands at the bottom.
    let drawing: ReturnType<typeof setTimeout> | null = null
    const parsed = terminal.onWriteParsed(() => {
      drawing ??= setTimeout(() => {
        drawing = null
        setText(terminalBufferText(terminal))
      }, FRAME_MS)
    })
    return () => {
      if (drawing !== null) clearTimeout(drawing)
      parsed.dispose()
      terminal.dispose()
      terminalRef.current = null
    }
    // As the subscription (`useTerminalOutput`). ★Do not put `follow` in★: its `pin` is stable for the whole mount (ADR-0242 · `useScrollFollow`).
  }, [viewId, agentId])

  useTerminalOutput({
    terminalRef,
    viewId,
    agentId,
    listedCols,
    listedRows,
    listIsCurrent: isPhone(),
    onPhase: setPhase,
    onReset: follow.pin, // ADR-0242: the new incarnation's history lands at the bottom.
  })

  return (
    <div style={{ width: '100%', height: '100%', position: 'relative', boxSizing: 'border-box' }}>
      {/* Scroll surface = the shared ScrollArea seam (ADR-0053) — replaces the old raw <pre overflow:auto> with an overlay scrollbar.
          The ref is forwarded to the Viewport (the real scroll node), which becomes the node that scroll-follow (ADR-0242) measures and writes.
          data-dom-mode / data-agent-id: the markers for checking whether DOM mode is mounted and its target in cdp eval/tests are kept on the inner
          <pre> (the observed text node) (same convention as RichSlot — readable via textContent).
          No input handling — read-only observer (input goes via TerminalSlot/agentClient.writeStdin, see the file header). */}
      <ScrollArea
        ref={follow.viewportRef}
        style={{ width: '100%', height: '100%', background: 'var(--bg)' }}
      >
        <pre
          {...TOUCH_SELECTS}
          data-dom-mode="1"
          data-agent-id={agentId}
          style={{
            margin: 0,
            padding: '4px 8px',
            boxSizing: 'border-box',
            whiteSpace: 'pre-wrap',
            wordBreak: 'break-word',
            color: 'var(--text)',
            fontFamily: 'var(--font-terminal)',
            fontSize: '13px',
          }}
        >
          {text}
        </pre>
        <JumpToBottom follow={follow} />
      </ScrollArea>
      {agentUnavailable && <SlotAbsenceCover agentId={agentId} connected={connected} phase={phase} />}
    </div>
  )
}

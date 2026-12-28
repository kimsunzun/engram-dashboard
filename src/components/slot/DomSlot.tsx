//! DomSlot — plain-text DOM render slot for debugging/observation (§5 LLM-first control).
//!
//! ★Role★: draws the same output stream as TerminalSlot as a plain `<pre>` instead of xterm — WebglAddon rasterizes terminal output to canvas, so `document.body.innerText`/CDP eval cannot read it. DomSlot strips ANSI from the same bytes so eval can.
//! ★The subscription discipline mirrors TerminalSlot as is★ (per-line comments give the reasons).
//! ★Scope★: read-only observer, no input handling (input goes via TerminalSlot/agentClient.writeStdin). Not a terminal emulator — `terminalPlainText.ts` makes the text; what it does not show right is in its header.
//! ★backfill (ADR-0046)★: every mount/swap/remount gets the daemon ring in full via requestReplay through the per-view (slot) buffering→marker flush path.

import { useEffect, useState } from 'react'

import { agentClient } from '../../api/clientFactory'
import { FRAME_TAG_TERMINAL_BYTES } from '../../api/wsFrame'
import type { OutputSubscription, ViewPhase } from '../../api/agentClient'
import { TOUCH_SELECTS } from '../../device/presses'
import { ScrollArea } from '../ui/scroll-area'
import { SlotAbsenceCover } from './RuntimePanels'
import { useAgentAbsence } from './useAgentAbsence'
import { useScrollFollow } from './scrollFollow/useScrollFollow'
import { JumpToBottom } from './scrollFollow/JumpToBottom'
import { PLAIN_TEXT_START, takePlainText } from './terminalPlainText'

interface DomSlotProps {
  /** Subscription key (ADR-0046) = slot id. Two slots with the same agentId also get independent subscriptions and independent progress (bug B resolved). */
  viewId: string
  agentId: string
}

// Cap on accumulated text (~200KB): observation needs only recent output, so on overflow the front is cut.
const MAX_TEXT_LEN = 200_000

export default function DomSlot({ viewId, agentId }: DomSlotProps) {
  const [text, setText] = useState('')
  const follow = useScrollFollow(viewId)
  const [phase, setPhase] = useState<ViewPhase | null>(null)

  const { connected, unavailable: agentUnavailable } = useAgentAbsence(agentId, phase)

  useEffect(() => {
    setText('') // C2: StrictMode duplicate prevention
    setPhase(null)
    follow.pin() // ADR-0242: the history that arrives after clearing lands at the bottom.
    // stream=true keeps multibyte UTF-8 straddling chunk boundaries; swapped on another incarnation (onReset) so the previous incarnation's incomplete bytes do not stick a broken char onto the new replay.
    let decoder = new TextDecoder()
    const lastSeq = { current: -1 } // T-2/G-2: seq dedup (component defense — the client also dedups internally)
    // FIX-3: what the last chunk leaves for the next (same lifecycle as the text accumulator, reset on every resubscribe).
    let plainText = PLAIN_TEXT_START

    let sub: OutputSubscription | null = null
    let cancelled = false

    agentClient
      .subscribeOutput(
        viewId,
        agentId,
        chunk => {
          if (cancelled) return
          if (chunk.seq <= lastSeq.current) return
          lastSeq.current = chunk.seq
          // ★tag gate (S15/ADR-0045)★: DOM mode draws raw terminal bytes (tag0) only; tag1 (StructuredEvent JSON) is ignored like TerminalSlot — otherwise its JSON would go through ANSI strip and pollute the <pre>. seq is already advanced above, so dedup stays consistent.
          if (chunk.tag !== FRAME_TAG_TERMINAL_BYTES) return
          const { text: piece, state } = takePlainText(plainText, decoder.decode(chunk.bytes, { stream: true }))
          plainText = state
          setText(prev => {
            const next = prev + piece
            return next.length > MAX_TEXT_LEN ? next.slice(next.length - MAX_TEXT_LEN) : next
          })
        },
        state => {
          if (cancelled) return
          setPhase(state)
        },
        // Clearing duty and mandatory onReset pass-through as in TerminalSlot (an empty <pre> reads as "nothing happened"). Own addition: chunk-boundary state belongs to the previous incarnation too — a held incomplete multibyte puts a replacement char before the new replay, an incomplete ESC tail would swallow its first bytes, and the old cursor row would add blank lines.
        () => {
          if (cancelled) return
          setText('')
          follow.pin() // ADR-0242: the new incarnation's history lands at the bottom.
          lastSeq.current = -1
          plainText = PLAIN_TEXT_START
          decoder = new TextDecoder()
        },
      )
      .then(handle => {
        if (cancelled) {
          handle.unsubscribe()
          return
        }
        sub = handle
      })
      .catch((e: unknown) => console.error('[DomSlot] subscribe failed:', e)) // as TerminalSlot

    return () => {
      cancelled = true
      sub?.unsubscribe()
    }
    // ★The incarnation (epoch) is not in this trigger — clearing is onReset alone (as TerminalSlot).★
    // ★Renderer swap/remount is covered by resubscribe with a full requestReplay backfill (ADR-0046)★. viewId is the subscription key (two slots with the same agentId are independent). ★Do not put `follow` in★: its `pin` is stable for the whole mount (ADR-0242 · `useScrollFollow`).
  }, [viewId, agentId])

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

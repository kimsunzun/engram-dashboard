// The output of a terminal, an agent's or a plain one, drawn into an xterm `Terminal` — for the terminal slot, which shows that terminal, and for the DOM view, which only
//   reads its text. What a slot does with its own size stays in the slot (`TerminalView.tsx` `changeSize`); nothing here sends a size or an input.

import { useEffect, useRef, type RefObject } from 'react'
import type { Terminal } from '@xterm/xterm'

import type { OutputSubscription, StreamOwner, ViewPhase } from '../../api/agentClient'
import { agentClient } from '../../api/clientFactory'
import { FRAME_TAG_TERMINAL_BYTES } from '../../api/wsFrame'

/**
 * What xterm is told of a Windows console: grown rows are added empty at the bottom instead of pulled out of the scrollback, as the console itself does. The build number is fixed, not
 * the real one: below 21376 xterm turns reflow off and guesses which lines are wrapped.
 */
// ADR-0564
const WINDOWS_CONSOLE = { backend: 'conpty', buildNumber: 21376 } as const

/**
 * RIS: xterm's own `reset()`, but in order with the bytes it already has. `Terminal.reset()` acts at once and leaves those bytes to be drawn into the empty screen. RIS also ends the
 * sequence or the character they may stop in the middle of. Bytes, not a string: only bytes end an unfinished UTF-8 character.
 */
// ADR-0564
const TERMINAL_RESET = new Uint8Array([0x1b, 0x63])

/** The screen and the lines above it are empty and every mode is off once the bytes of before are parsed. */
export const resetTerminal = (terminal: Terminal): void => writeTerminal(terminal, TERMINAL_RESET)

/** Every write to xterm goes through here. xterm throws while 50 MB wait to be parsed, and a throw would stop the flush of a replay halfway: the view would never go live. */
export function writeTerminal(terminal: Terminal, data: Uint8Array | string, parsed?: () => void): void {
  try {
    terminal.write(data, parsed)
  } catch (e) {
    console.error('[terminalOutput] terminal write failed:', e)
  }
}

/** Runs `change` once xterm has parsed the bytes it already has. A throw inside a write callback stops xterm's parser for good, so none leaves it. */
// ADR-0564
export function whenParsed(terminal: Terminal, change: () => void): void {
  writeTerminal(terminal, '', () => {
    try {
      change()
    } catch (e) {
      console.error('[terminalOutput] terminal change failed:', e)
    }
  })
}

export interface TerminalOutput {
  /** Set by an effect above the hook's call, and `null` again once that terminal is disposed. */
  terminalRef: RefObject<Terminal | null>
  /** Subscription key (ADR-0046) = slot id. */
  viewId: string
  /** The agent's id, or the plain terminal's. */
  agentId: string | null
  /** Absent = an agent's. */
  owner?: StreamOwner
  /** The size the terminal has in the list, for a terminal that follows it. 0 = not known, or this terminal has a size of its own. */
  listedCols: number
  listedRows: number
  /**
   * Whether that row is told of every change of the size. Only a phone's is (ADR-0555): there the terminal takes the listed size after a replay. On the PC the row keeps an old one, so the
   * terminal stays at the size the replay ended with. That is the console's until another slot resizes it: a terminal without a size of its own (the DOM view) then reads bytes of the new size
   * at the old one, until its next replay.
   */
  listIsCurrent: boolean
  /** The phase the subscription announces, `null` when a new one starts; with `'live'` the agent's incarnation (`ReplayLiveInfo.epoch`). */
  onPhase: (phase: ViewPhase | null, epoch?: number) => void
  /** The screen is being cleared for another replay. */
  onReset?: () => void
  /** Output was written to the terminal. */
  onOutput?: () => void
}

/** Subscribes the terminal to its program's output. */
export function useTerminalOutput({ terminalRef, viewId, agentId, owner, listedCols, listedRows, listIsCurrent, onPhase, onReset, onOutput }: TerminalOutput): void {
  const listedSizeRef = useRef({ cols: listedCols, rows: listedRows })
  listedSizeRef.current = { cols: listedCols, rows: listedRows }
  /** The listed size the terminal was last told to take. Its own size can be another one: a replay passes through the sizes of the past. */
  // ADR-0567
  const takenSizeRef = useRef(listedSizeRef.current)

  /** The terminal takes the size the list has when the bytes of before are parsed. Not known (0): it keeps the one it has. */
  // ADR-0555 · ADR-0567
  const takeListedSize = (terminal: Terminal) =>
    whenParsed(terminal, () => {
      const { cols, rows } = listedSizeRef.current
      if (terminalRef.current === terminal && cols > 0 && rows > 0) terminal.resize(cols, rows)
    })

  useEffect(() => {
    const terminal = terminalRef.current
    if (!agentId || !terminal) return

    let sub: OutputSubscription | null = null
    let cancelled = false

    resetTerminal(terminal) // C2: StrictMode duplicate prevention
    onPhase(null) // The phase of a new subscription is set again by that subscription's notification.
    const lastSeq = { current: -1 } // T-2/G-2: seq dedup (component defense — the client also dedups internally)

    agentClient
      .subscribeOutput(
        viewId,
        agentId,
        chunk => {
          if (cancelled) return
          if (chunk.seq <= lastSeq.current) return
          lastSeq.current = chunk.seq
          // ★tag gate (S15/ADR-0045)★: only terminal raw bytes (tag0) are written to xterm; tag1 (StructuredEvent JSON) is ignored — symmetric with RichSlot ignoring tag0.
          //   A terminal attached to a structured agent (renderModeOverride · multiple subscriptions) or a wiring bug leaking tag1 into the shared stream would otherwise print JSON bytes into xterm. seq was already advanced above (one seq space), so skipping tag1 keeps dedup consistent.
          if (chunk.tag !== FRAME_TAG_TERMINAL_BYTES) return
          writeTerminal(terminal, chunk.bytes) // Decoding ends inside the client (transport encapsulation)
          onOutput?.()
        },
        // The screen is not touched on a phase — 'buffering' includes same-incarnation resume, so clearing there would flicker a briefly disconnected slot every time.
        (state, info) => {
          if (cancelled) return
          // The replay is written by now but not parsed: only after that the terminal can leave its last size. Before the caller's own change, which comes on top of it.
          if (state === 'live' && listIsCurrent) takeListedSize(terminal)
          onPhase(state, info?.epoch)
        },
        // ★The clearing callback must be passed in all three slots (canonical statement — RichSlot mirrors this place)★: right after calling it the router delivers another incarnation's full replay in the same tick and drops the progress cursor.
        //   Without it only the cursor goes back to 0 while the screen holds the previous incarnation, so the replay is drawn over it with no error anywhere. The screen and this local guard are cleared **together** — guard only: content piles up; screen only: frames renumbered from 0 are all dropped and it stays blank.
        //   The guard filters what is handed over from here on, so it is cleared at once; the screen is cleared behind the bytes handed over before.
        () => {
          if (cancelled) return
          resetTerminal(terminal)
          lastSeq.current = -1
          onReset?.()
        },
        // ADR-0564: the bytes that follow were made for this size, so they are drawn at it; the slot's own size or the listed one comes after them ('live' above). The option and `resize` act at once, so both wait for the bytes of before.
        pty => {
          if (cancelled) return
          whenParsed(terminal, () => {
            if (cancelled) return
            terminal.options.windowsPty = pty.conpty ? WINDOWS_CONSOLE : {}
            terminal.resize(pty.cols, pty.rows)
          })
        },
        // ADR-0567: the console's size changed here. The bytes of before are still to be parsed at the old one, so the change waits for them too. Nothing is sent.
        (cols, rows) => {
          if (cancelled) return
          whenParsed(terminal, () => {
            if (!cancelled) terminal.resize(cols, rows)
          })
        },
        owner,
      )
      .then(handle => {
        if (cancelled) {
          handle.unsubscribe()
          return
        }
        sub = handle
      })
      // Not the way a missing connection or agent shows: those are phases.
      .catch((e: unknown) => console.error('[terminalOutput] subscribe failed:', e))

    return () => {
      cancelled = true
      // ADR-0046: detaches this view's callback only — the window's output Channel stays (`tauriTransport.ts`) and no wire Unsubscribe is sent from here.
      sub?.unsubscribe()
    }
    // ★The incarnation (epoch) is not in this trigger★: clearing the screen is onReset alone. Mixed in here, every span where the value wavers (re-spawn, daemon restart) would replace the whole subscription, so **before the replay arrives** the reset above erases the screen (the daemon ring is already gone — no recovery),
    //   and the replacement loses the incarnation marker so the rotation decision (protocolClient.observeRoster, ADR-0164) cannot stand.
    // viewId included — it is the subscription key (ADR-0046) so a change resubscribes (in practice key=viewId so a slot swap is a remount).
    // The callbacks are those of the render the subscription began in: they read refs and stable setters only.
  }, [viewId, agentId])

  // ADR-0555: the listed size changed. What this terminal holds was drawn for the old size — so all of it is asked for
  //   again and drawn once more. The old picture stays until the output is here (`replayView`).
  // ADR-0567: compared with the listed size taken last, not with the terminal's: while a replay is parsed that is one of the past, which can equal the new one.
  // Below the subscription effect: with another agent in the slot, the subscription it asks for is already the new one.
  useEffect(() => {
    const terminal = terminalRef.current
    if (!terminal || listedCols <= 0 || listedRows <= 0) return
    const taken = takenSizeRef.current
    if (taken.cols === listedCols && taken.rows === listedRows) return
    takenSizeRef.current = { cols: listedCols, rows: listedRows }
    takeListedSize(terminal)
    agentClient.replayView(viewId)
  }, [viewId, agentId, listedCols, listedRows])
}

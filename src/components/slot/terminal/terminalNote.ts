// What the app itself writes into a terminal: a few grey lines under the last output of a program that is gone — how it ended and the key that starts it again.
//   They are written into xterm and never to the program, as Windows Terminal writes its own (`ControlCore.cpp`).
// ★Output always goes above them★: a list that says "ended" and the last output come by different ways, so output can come after the lines were written. The
//   whole replay is then asked for again and the lines are written under it once more. The same when the lines change, as with the language, and when a replay
//   that only goes on from where the view was (a reconnect, output that was cut off) drew more under lines that stood.
// ADR-0603

import { useEffect, useRef, type RefObject } from 'react'
import type { Terminal } from '@xterm/xterm'

import type { ViewPhase } from '../../../api/agentClient'
import { agentClient } from '../../../api/clientFactory'
import { escapeControls } from '../../../lib/launchText'
import { resetTerminal, whenParsed, writeTerminal } from '../terminalOutput'

export interface TerminalNote {
  lines: string[]
  /** The program never ran, so no output is under the lines: the screen holds them alone. */
  alone: boolean
}

/** `--text-muted` of the dark theme (`theme.css`), in numbers: the terminal is dark in every theme (ADR-0546 decision 3). 7:1 on its background. */
const MUTED = '\x1b[38;2;169;169;169m'

const textOf = (lines: string[]): string => `${MUTED}${lines.map(escapeControls).join('\r\n')}\x1b[0m`

/** The cursor goes under the last line that has text on it. The program may have left it anywhere, with a part of the screen set to scroll. */
function toTheEnd(terminal: Terminal): string {
  const { active } = terminal.buffer
  let row = terminal.rows
  while (row > 0 && !active.getLine(active.baseY + row - 1)?.translateToString(true)) row -= 1
  return `\x1b[0m\x1b[r\x1b[?6l\x1b[${Math.max(row, 1)};1H${row > 0 ? '\r\n' : ''}`
}

interface Noted {
  terminalRef: RefObject<Terminal | null>
  viewId: string
  note: TerminalNote | null
}

/** What the terminal's output subscription has to tell it (`TerminalOutput` of `terminalOutput.ts`). */
export interface NotedOutput {
  onPhase(phase: ViewPhase | null): void
  onReset(): void
  onOutput(): void
}

export function useTerminalNote({ terminalRef, viewId, note }: Noted): NotedOutput {
  const latest = useRef(note)
  latest.current = note
  /** The output is all here as far as it will come. */
  const settled = useRef(false)
  /** The lines that stand in the terminal. */
  const written = useRef<string | null>(null)
  const wroteAlone = useRef(false)
  /** Output was drawn under the lines while more was on its way: at its end all of it is asked for again. */
  const passed = useRef(false)

  const write = (): void => {
    const terminal = terminalRef.current
    const now = latest.current
    if (terminal === null) return
    if (now === null) {
      // It runs. What stood alone goes at once: no output was under it, so the first replay clears nothing.
      if (written.current !== null && wroteAlone.current) {
        written.current = null
        resetTerminal(terminal)
      }
      return
    }
    const text = textOf(now.lines)
    if (text === written.current) return
    wroteAlone.current = now.alone
    if (now.alone) {
      written.current = text
      resetTerminal(terminal)
      writeTerminal(terminal, text)
    } else if (settled.current) {
      if (written.current !== null) return again()
      written.current = text
      whenParsed(terminal, () => {
        if (terminalRef.current === terminal && written.current === text) writeTerminal(terminal, toTheEnd(terminal) + text)
      })
    }
  }
  const again = (): void => {
    written.current = null
    passed.current = false
    settled.current = false
    agentClient.replayView(viewId)
  }

  const key = note === null ? null : textOf(note.lines)
  useEffect(write, [key, note?.alone])

  return {
    onPhase: phase => {
      // A new subscription has just cleared the terminal.
      if (phase === null) written.current = null
      if (written.current === null) passed.current = false
      // 'error': no replay will come, and the lines are still to be read.
      settled.current = phase === 'live' || phase === 'error'
      if (phase === 'live' && passed.current) again()
      else write()
    },
    onReset: () => {
      written.current = null
      passed.current = false
    },
    onOutput: () => {
      if (written.current === null || latest.current === null) return
      if (settled.current) again()
      else passed.current = true
    },
  }
}

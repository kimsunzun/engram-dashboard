// Pasting into a terminal and what copying from it needs (`terminals.ts`): takes every paste event of the terminal before xterm does, applies the rule
//   (`pasteRule.ts`) and asks its question.
// ★No text of a clipboard reaches the program past this★: xterm's own paste would send control characters as they are. The text is never logged.
// ADR-0584

import { useEffect, useRef, type ReactNode, type RefObject } from 'react'
import type { Terminal } from '@xterm/xterm'

import type { ViewPhase } from '../../../api/agentClient'
import { reportClickFailure } from '../../../commands/dispatch'
import { heldKeyIsUnbound } from '../../../commands/keybindings'
import { isPhone } from '../../../device/phone'
import { t } from '../../../i18n'
import { useAgentStore } from '../../../store/agentStore'
import { basename } from '../../../util/basename'
import { useConfirm } from '../../ui/ConfirmDialog'
import { whenParsed } from '../terminalOutput'
import { asOneLine, CTRL_V, PASTE_COMMAND, pasteData, pasteRule, type PasteAction } from './pasteRule'
import { registerTerminal, type PasteTarget } from './terminals'

/** The program the person chose for the agent; one started inside it is not known here. */
function runsPowerShell(agentId: string): boolean {
  const command = useAgentStore.getState().profiles.find(profile => profile.id === agentId)?.command
  return command?.kind === 'Program' && /^(pwsh|powershell)(\.exe)?$/i.test(basename(command.program))
}

export interface TerminalPaste {
  /** The question, drawn by the slot. */
  dialog: ReactNode
  /** Set while a pasted text goes through the terminal's `onData`: what to do when the daemon refuses it. */
  refused: RefObject<((error: unknown) => void) | null>
  /** To be told every phase of the terminal's subscription and every clearing of its screen (`terminalOutput.ts`). */
  notePhase(phase: ViewPhase | null): void
  noteReset(): void
}

interface Shown {
  /** Both are set by an effect above the hook's call. */
  terminalRef: RefObject<Terminal | null>
  containerRef: RefObject<HTMLElement | null>
  agentIdRef: RefObject<string | null>
  /** No input is sent now. */
  unavailableRef: RefObject<boolean>
  /** The agent ended. */
  gone: boolean
}

export function useTerminalPaste({ terminalRef, containerRef, agentIdRef, unavailableRef, gone }: Shown): TerminalPaste {
  const { ask, dialog } = useConfirm()
  const refused = useRef<((error: unknown) => void) | null>(null)
  const asking = useRef(false)
  const run = useRef(0)
  /** The replay is parsed, so `terminal.modes` is the program's. */
  const modesKnown = useRef(false)
  const live = useRef(false)
  const phases = useRef(0)
  const learnModes = (): void => {
    const terminal = terminalRef.current
    const now = phases.current
    if (!live.current || !terminal) return
    whenParsed(terminal, () => {
      if (now === phases.current) modesKnown.current = true
    })
  }

  useEffect(() => {
    if (gone) run.current += 1
  }, [gone])

  useEffect(() => {
    const container = containerRef.current
    if (!container) return

    const pasteTarget = (): PasteTarget | null => {
      const agentId = agentIdRef.current
      if (agentId === null || unavailableRef.current) return null
      if (modesKnown.current) return { agentId, run: run.current }
      // xterm refuses the write that would tell when too much waits to be parsed: asked again, or no paste would ever go.
      learnModes()
      return null
    }
    const stillShown = (target: PasteTarget): boolean => {
      const now = pasteTarget()
      return now !== null && now.agentId === target.agentId && now.run === target.run
    }
    const bracketed = (): boolean => terminalRef.current?.modes.bracketedPasteMode === true
    const rule = (text: string, target: PasteTarget, ctrlV: boolean): PasteAction =>
      pasteRule(text, { bracketed: bracketed(), powerShell: runsPowerShell(target.agentId), phone: isPhone(), ctrlV })
    /** Through xterm, as typed text goes: in order with it, and the view goes down to the input. */
    const send = (data: string): void => {
      refused.current = error => reportClickFailure(PASTE_COMMAND, error)
      try {
        terminalRef.current?.input(data)
      } finally {
        refused.current = null
      }
    }

    const paste = (text: string, target: PasteTarget): void => {
      if (asking.current || !stillShown(target)) return
      const action = rule(text, target, false)
      if (action.kind === 'send') send(action.data)
      if (action.kind !== 'ask') return
      asking.current = true
      void ask({
        testId: 'terminal-paste',
        title: t('terminal.pasteTitle', { count: String(action.lines) }),
        body: (
          <div style={{ fontFamily: 'var(--font-terminal, monospace)', whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{action.preview.join('\n')}</div>
        ),
        confirmLabel: t('terminal.paste'),
        alternativeLabel: t('terminal.pasteAsOneLine'),
        defaultAnswer: 'confirm',
        hideId: 'terminal-paste',
      }).then(answer => {
        asking.current = false
        if (answer === 'cancel' || !stillShown(target)) return
        // The program may have switched bracketed paste on or off meanwhile.
        send(pasteData(answer === 'alternative' ? asOneLine(text) : text, bracketed()))
      })
    }

    const onPaste = (e: ClipboardEvent): void => {
      e.preventDefault()
      e.stopPropagation()
      // A person who unbound a paste key wants nothing from it, but the browser pastes on it all the same.
      if (heldKeyIsUnbound()) return
      const target = pasteTarget()
      if (target !== null) paste(e.clipboardData?.getData('text/plain') ?? '', target)
    }
    // Capture phase, above xterm's element: xterm listens there and on its textarea.
    container.addEventListener('paste', onPaste, true)
    const unregister = registerTerminal(container, {
      selection: () => terminalRef.current?.getSelection() ?? '',
      clearSelection: () => terminalRef.current?.clearSelection(),
      pasteTarget,
      paste,
      shellPastes: () => {
        const target = pasteTarget()
        return target !== null && rule('', target, true).kind === 'shell'
      },
      pasteByShell: () => terminalRef.current?.input(CTRL_V),
    })
    return () => {
      container.removeEventListener('paste', onPaste, true)
      unregister()
    }
  }, [ask])

  return {
    dialog,
    refused,
    notePhase: phase => {
      phases.current += 1
      modesKnown.current = false
      live.current = phase === 'live'
      // A new subscription: another agent.
      if (phase === null) run.current += 1
      learnModes()
    },
    noteReset: () => {
      run.current += 1
    },
  }
}

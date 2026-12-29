// Pasting into a terminal and what copying from it needs (`terminals.ts`): takes the terminal's paste events before xterm does, applies the rule
//   (`pasteRule.ts`) and asks its question.
// ★No paste event reaches xterm★, whose own paste would send control characters as they are. A phone's keyboard can put its clipboard in with no paste event:
//   what comes as inserted text goes by the rule too, but only where it says it is a paste or holds a line break or a control character; one line of plain
//   text is not told from typing and goes in as typing does. The text is never logged.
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
import { asOneLine, CTRL_V, isNoTyping, PASTE_COMMAND, PASTE_MAX_BYTES, pasteData, pasteRule, tooLargeToPaste, type PasteAction } from './pasteRule'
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
  /** To be told every phase of the terminal's subscription (`terminalOutput.ts`); `epoch` = the agent's incarnation, with `'live'`. */
  notePhase(phase: ViewPhase | null, epoch?: number): void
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
  /** The incarnation of the latest replay. ★Not the clearings of the screen★: a phone's terminal is cleared for every other size, too. */
  const incarnation = useRef<number | null>(null)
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
    /** Where in xterm's textarea the latest composition began. */
    let composedFrom = 0
    /** What an IME finished composing stands in `field` after `from` until xterm's timer reads it from there and sends it; `null` = nothing waits. */
    let unsent: { field: HTMLTextAreaElement; from: number } | null = null
    /**
     * What was composed goes first, or a paste right after a syllable stands before it: xterm hurries its timer only for a key it gets, not for one the
     * keymap took. Taken out of the textarea, so xterm finds nothing to send.
     */
    const sendComposed = (): void => {
      if (unsent === null) return
      const { field, from } = unsent
      unsent = null
      const text = field.value.slice(from)
      field.value = field.value.slice(0, from)
      terminalRef.current?.input(text)
    }
    /** Through xterm, as typed text goes: in order with it, and the view goes down to the input. */
    const send = (data: string): void => {
      sendComposed()
      refused.current = error => reportClickFailure(PASTE_COMMAND, error)
      try {
        terminalRef.current?.input(data)
      } finally {
        refused.current = null
      }
    }

    const paste = (text: string, target: PasteTarget): void => {
      if (asking.current || !stillShown(target)) return
      if (tooLargeToPaste(text)) {
        reportClickFailure(PASTE_COMMAND, new Error(t('terminal.pasteTooLarge', { limit: String(PASTE_MAX_BYTES / 1024 / 1024) })))
        return
      }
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
      pasteNow(e.clipboardData?.getData('text/plain') ?? '')
    }
    const pasteNow = (text: string): void => {
      const target = pasteTarget()
      if (target !== null) paste(text, target)
    }
    const onBeforeInput = (e: InputEvent): void => {
      // Part of a composition: looked at when that ends.
      if (!e.cancelable) return
      const text = e.data ?? e.dataTransfer?.getData('text/plain') ?? ''
      if (e.inputType !== 'insertFromPaste' && !isNoTyping(text)) return
      e.preventDefault()
      e.stopPropagation()
      pasteNow(text)
    }
    const onCompositionStart = (e: CompositionEvent): void => {
      composedFrom = (e.target as HTMLTextAreaElement).value.length
    }
    const onCompositionEnd = (e: CompositionEvent): void => {
      const field = e.target as HTMLTextAreaElement
      const text = field.value.slice(composedFrom)
      if (isNoTyping(text)) {
        field.value = field.value.slice(0, composedFrom)
        pasteNow(text)
        return
      }
      // xterm's first timer sends all that was composed by then.
      unsent ??= { field, from: composedFrom }
      setTimeout(() => {
        unsent = null
      }, 0)
    }
    // Capture phase, above xterm's element: xterm listens there and on its textarea.
    container.addEventListener('paste', onPaste, true)
    container.addEventListener('beforeinput', onBeforeInput, true)
    container.addEventListener('compositionstart', onCompositionStart, true)
    // Not in the capture phase: xterm sets its timer on the textarea first, so the timer here ends after it.
    container.addEventListener('compositionend', onCompositionEnd)
    const unregister = registerTerminal(container, {
      hasSelection: () => terminalRef.current?.hasSelection() === true,
      selection: () => terminalRef.current?.getSelection() ?? '',
      clearSelection: () => terminalRef.current?.clearSelection(),
      pasteTarget,
      paste,
      shellPastes: () => {
        const target = pasteTarget()
        return target !== null && rule('', target, true).kind === 'shell'
      },
      pasteByShell: () => {
        sendComposed()
        terminalRef.current?.input(CTRL_V)
      },
    })
    return () => {
      container.removeEventListener('paste', onPaste, true)
      container.removeEventListener('beforeinput', onBeforeInput, true)
      container.removeEventListener('compositionstart', onCompositionStart, true)
      container.removeEventListener('compositionend', onCompositionEnd)
      unregister()
    }
  }, [ask])

  return {
    dialog,
    refused,
    notePhase: (phase, epoch) => {
      if (epoch !== undefined && epoch !== incarnation.current) {
        incarnation.current = epoch
        run.current += 1
      }
      phases.current += 1
      modesKnown.current = false
      live.current = phase === 'live'
      // A new subscription: another agent.
      if (phase === null) run.current += 1
      learnModes()
    },
  }
}

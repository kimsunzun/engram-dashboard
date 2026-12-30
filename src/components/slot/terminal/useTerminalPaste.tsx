// Pasting into a terminal and what copying from it needs (`terminals.ts`): takes the terminal's paste events before xterm does, applies the rule
//   (`pasteRule.ts`) and asks its question.
// ★No paste event reaches xterm★, whose own paste would send control characters as they are. A phone's keyboard can put its clipboard in with no paste event:
//   what comes as inserted text goes by the rule too, but only where it says it is a paste or holds a line break or a control character; one line of plain
//   text is not told from typing and goes in as typing does. The text is never logged.
// ADR-0584

import { useEffect, useRef, type ReactNode, type RefObject } from 'react'
import type { Terminal } from '@xterm/xterm'

import type { ViewPhase } from '../../../api/agentClient'
import { isConfirmHidden } from '../../../api/confirmHidden'
import { reportClickFailure } from '../../../commands/dispatch'
import { heldKeyIsUnbound } from '../../../commands/keybindings'
import { isPhone } from '../../../device/phone'
import { t } from '../../../i18n'
import { useAgentStore } from '../../../store/agentStore'
import { basename } from '../../../util/basename'
import { useConfirm } from '../../ui/ConfirmDialog'
import { whenParsed } from '../terminalOutput'
import { asOneLine, CTRL_V, isNoTyping, PASTE_COMMAND, PASTE_MAX_BYTES, pasteData, pasteRule, tooLargeToPaste, type PasteAction } from './pasteRule'
import { registerTerminal } from './terminals'

/** The agent a paste is for, fixed when its text comes: the answer to the question can come when the slot shows something else. */
interface PasteTarget {
  agentId: string
  /** Counts the agents and their incarnations shown in this terminal: a restarted agent is another one. */
  run: number
}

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
  /** Set by the effect that takes the composed text: lets go of what waits. */
  const dropComposed = useRef<() => void>(() => {})
  /** Another agent is in the terminal, or another incarnation: what was meant for the one before must not reach it, by xterm's timer either. */
  const nextRun = (): void => {
    run.current += 1
    dropComposed.current()
  }
  const learnModes = (): void => {
    const terminal = terminalRef.current
    const now = phases.current
    if (!live.current || !terminal) return
    whenParsed(terminal, () => {
      if (now === phases.current) modesKnown.current = true
    })
  }

  useEffect(() => {
    if (gone) nextRun()
  }, [gone])

  useEffect(() => {
    const container = containerRef.current
    if (!container) return

    /** Whom a paste would reach now; `null` = nobody: the agent is gone, its input is off, or what its program has switched on is not known yet. */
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
    /** Where in xterm's textarea the latest composition began, and whether it is still open. */
    let composedFrom = 0
    let composing = false
    /** What an IME finished composing stands in `field` after `from` until xterm's timer reads it from there and sends it; `null` = nothing waits. */
    let unsent: { field: HTMLTextAreaElement; from: number } | null = null
    const waiting = (): string => (unsent === null ? '' : unsent.field.value.slice(unsent.from, composing ? composedFrom : undefined))
    /** Out of the textarea, so xterm finds nothing to send; an open composition behind it goes too. */
    const takeComposed = (): string => {
      const text = waiting()
      if (unsent !== null) unsent.field.value = unsent.field.value.slice(0, unsent.from)
      unsent = null
      return text
    }
    dropComposed.current = takeComposed
    const sendWaiting = (): void => {
      const text = takeComposed()
      // Not as user input: xterm clears the selection on that, and the key that comes next may be there to copy it; a right press changes no selection.
      if (text !== '') terminalRef.current?.input(text, false)
    }
    /**
     * ★What was composed is sent before anything that would overtake it, or lose it before xterm's timer reads it★. Not under an open composition: the IME
     * writes in the textarea then.
     */
    const sendComposed = (): void => {
      if (!composing) sendWaiting()
    }
    /** What the paste keys pressed under an open composition do, in order, once the IME has finished it. */
    let afterSyllable: (() => void)[] = []
    /** A paste key was pressed under an open composition, and its paste event has not come yet. */
    let pasteKeyComposing = false
    const sentByXterm = terminalRef.current?.onData(data => {
      // Not the same text: xterm may send what was typed before the composition with it.
      if (unsent !== null && data.endsWith(waiting())) unsent = null
    })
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

    const putOff: ReturnType<typeof setTimeout>[] = []
    const paste = (text: string, target: PasteTarget, wasPutOff = false): void => {
      if (asking.current || !stillShown(target)) return
      if (composing && unsent !== null && !wasPutOff) {
        // The next syllable is begun already, so the one that waits is left to xterm's timer, which runs before this one. Once only: a syllable finished
        // since then comes after the paste.
        putOff.push(setTimeout(() => paste(text, target, true), 0))
        return
      }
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
      const underSyllable = pasteKeyComposing && composing
      pasteKeyComposing = false
      // A person who unbound a paste key wants nothing from it, but the browser pastes on it all the same.
      if (heldKeyIsUnbound()) return
      const text = e.clipboardData?.getData('text/plain') ?? ''
      const target = underSyllable ? pasteTarget() : null
      // The question about several lines does not wait: it takes the focus, and that ends the composition.
      if (target === null || asks(text, target)) pasteNow(text)
      else afterSyllable.push(() => paste(text, target))
    }
    const asks = (text: string, target: PasteTarget): boolean => rule(text, target, false).kind === 'ask' && !isConfirmHidden('terminal-paste')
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
      // Deleted before xterm sent it. Kept, it would stand for the place of the text composed now.
      if (waiting() === '') unsent = null
      composing = true
      composedFrom = (e.target as HTMLTextAreaElement).value.length
    }
    const onCompositionEnd = (e: CompositionEvent): void => {
      composing = false
      const field = e.target as HTMLTextAreaElement
      const text = field.value.slice(composedFrom)
      if (isNoTyping(text)) {
        field.value = field.value.slice(0, composedFrom)
        pasteNow(text)
      } else if (text !== '') {
        // xterm's first timer sends all that was composed by then.
        unsent ??= { field, from: composedFrom }
      }
      const waited = afterSyllable
      afterSyllable = []
      waited.forEach(act => act())
    }
    const onKeyDown = (e: KeyboardEvent): void => {
      // Before xterm gets the key: it would send what waits only as far as its last timer saw it. 229 = the IME's key.
      // Known limit: when the page was blocked from the first key of the syllable on, a Space right after it goes twice, and a "." typed right before it
      //   goes after the paste, because xterm's `_handleAnyTextareaChanges` finds them in the textarea only when its timer runs.
      if (e.keyCode !== 229) sendComposed()
    }
    let beforeRightClick = ''
    const onContextMenu = (): void => {
      sendComposed()
      beforeRightClick = terminalRef.current?.textarea?.value ?? ''
    }
    /** xterm has put the selected text in its textarea, for the Copy of a browser's menu; its timer would send that as typed. */
    const afterContextMenu = (): void => {
      const field = terminalRef.current?.textarea
      if (field) field.value = beforeRightClick
    }
    // Capture phase, above xterm's element: xterm listens there and on its textarea.
    container.addEventListener('paste', onPaste, true)
    container.addEventListener('beforeinput', onBeforeInput, true)
    container.addEventListener('compositionstart', onCompositionStart, true)
    container.addEventListener('compositionend', onCompositionEnd)
    container.addEventListener('keydown', onKeyDown, true)
    // xterm empties its textarea then, also under an open composition: the question takes the focus.
    container.addEventListener('blur', sendWaiting, true)
    container.addEventListener('contextmenu', onContextMenu, true)
    container.addEventListener('contextmenu', afterContextMenu)
    const unregister = registerTerminal(container, {
      hasSelection: () => terminalRef.current?.hasSelection() === true,
      selection: () => terminalRef.current?.getSelection() ?? '',
      clearSelection: () => terminalRef.current?.clearSelection(),
      pasteKey: () => {
        pasteKeyComposing = composing
      },
      shellPastes: () => {
        const target = pasteTarget()
        return target !== null && rule('', target, true).kind === 'shell'
      },
      pasteByShell: () => {
        const target = pasteTarget()
        const press = (): void => {
          if (target === null || !stillShown(target)) return
          sendComposed()
          terminalRef.current?.input(CTRL_V)
        }
        if (composing) afterSyllable.push(press)
        else press()
      },
    })
    return () => {
      container.removeEventListener('paste', onPaste, true)
      container.removeEventListener('beforeinput', onBeforeInput, true)
      container.removeEventListener('compositionstart', onCompositionStart, true)
      container.removeEventListener('compositionend', onCompositionEnd)
      container.removeEventListener('keydown', onKeyDown, true)
      container.removeEventListener('blur', sendWaiting, true)
      container.removeEventListener('contextmenu', onContextMenu, true)
      container.removeEventListener('contextmenu', afterContextMenu)
      putOff.forEach(clearTimeout)
      sentByXterm?.dispose()
      unregister()
    }
  }, [ask])

  return {
    dialog,
    refused,
    notePhase: (phase, epoch) => {
      if (epoch !== undefined && epoch !== incarnation.current) {
        // The first replay of a subscription is no change: what was typed before its end is for this agent.
        if (incarnation.current !== null) nextRun()
        incarnation.current = epoch
      }
      phases.current += 1
      modesKnown.current = false
      live.current = phase === 'live'
      // A new subscription: another agent.
      if (phase === null) {
        nextRun()
        incarnation.current = null
      }
      learnModes()
    },
  }
}

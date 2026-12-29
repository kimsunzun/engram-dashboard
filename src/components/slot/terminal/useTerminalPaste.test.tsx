// Pasting into the terminal of a slot (ADR-0584): every paste event is taken before xterm, the rule is applied to the mode the program has then, the question
//   and each of its answers, and what happens when the agent changed meanwhile.
// xterm is not opened (jsdom draws nothing): its parser, its modes and its input are the real ones, its elements a stand-in that pastes as xterm does.

import type { Terminal as XTerm } from '@xterm/xterm'
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { OutputChunk, ReplayLiveInfo, ViewPhase } from '../../../api/agentClient'
import { FRAME_TAG_TERMINAL_BYTES } from '../../../api/wsFrame'

class Observer {
  observe() {}
  unobserve() {}
  disconnect() {}
  takeRecords() {
    return []
  }
}
globalThis.ResizeObserver = Observer as unknown as typeof ResizeObserver
globalThis.IntersectionObserver = Observer as unknown as typeof IntersectionObserver

const state = vi.hoisted(() => ({
  terminal: null as unknown,
  seq: 0,
  onChunk: null as ((c: OutputChunk) => void) | null,
  onState: null as ((s: ViewPhase, info?: ReplayLiveInfo) => void) | null,
  onReset: null as (() => void) | null,
  sent: [] as [agent: string, text: string][],
  refusal: null as Error | null,
}))
vi.mock('../../../api/clientFactory', () => ({
  agentClient: {
    subscribeOutput: vi.fn(
      async (_viewId: string, _agentId: string, onChunk: (c: OutputChunk) => void, onState: (s: ViewPhase, info?: ReplayLiveInfo) => void, onReset: () => void) => {
        Object.assign(state, { onChunk, onState, onReset })
        return { unsubscribe: vi.fn() }
      },
    ),
    writeStdin: vi.fn(async (agent: string, bytes: Uint8Array) => {
      state.sent.push([agent, new TextDecoder().decode(bytes)])
      if (state.refusal) throw state.refusal
    }),
    resizePty: vi.fn(async () => undefined),
    connectionState: 'connected',
    onConnectionStateChange: (cb: (s: string) => void) => {
      cb('connected')
      return () => {}
    },
  },
  getAgentClient: vi.fn(),
}))

vi.mock('@xterm/xterm', async importActual => {
  const actual = await importActual<typeof import('@xterm/xterm')>()
  return {
    Terminal: class extends actual.Terminal {
      constructor(options?: ConstructorParameters<typeof actual.Terminal>[0]) {
        super(options)
        state.terminal = this
      }
      open(parent: HTMLElement): void {
        const root = parent.appendChild(document.createElement('div'))
        root.className = 'xterm'
        root.appendChild(document.createElement('textarea'))
        root.addEventListener('paste', e => this.input(`xterm pasted ${(e as ClipboardEvent).clipboardData?.getData('text/plain')}`))
      }
    },
  }
})
vi.mock('@xterm/addon-fit', () => ({
  FitAddon: class {
    activate() {}
    dispose() {}
    fit() {}
  },
}))
vi.mock('@xterm/addon-webgl', () => ({ WebglAddon: class {} }))
vi.mock('@xterm/xterm/css/xterm.css', () => ({}))

const hidden = vi.hoisted(() => ({ ids: new Set<string>(), hide: vi.fn(async (_id: string) => ({})) }))
vi.mock('../../../api/confirmHidden', async importOriginal => ({
  ...(await importOriginal<typeof import('../../../api/confirmHidden')>()),
  isConfirmHidden: (id: string) => hidden.ids.has(id),
  hideConfirm: hidden.hide,
}))

import type { AgentInfo, AgentProfile } from '../../../api/types'
import { fakeKeybindingsClient, keybindingsSnapshot } from '../../../api/testing/fakeKeybindingsClient'
import { handleKeydown, installKeybindings } from '../../../commands/keybindings'
import { __resetKeyFailuresForTest, keyFailures } from '../../../keymap/keyFailures'
import { useAgentStore } from '../../../store/agentStore'
import { resetModalCloseForTest } from '../../ui/modalStack'
import TerminalSlot from '../TerminalSlot'
import { terminalOf } from './terminals'

const A = 'agent-a'
const B = 'agent-b'
const ON = '\x1b[?2004h'
const OFF = '\x1b[?2004l'
const SYLLABLE = '한' // hangul-ok
const inBracket = (text: string) => `\x1b[200~${text}\x1b[201~`

const row = (id: string, type = 'Running') => ({ id, cwd: 'C:/x', status: { type }, cols: 80, rows: 24, epoch: 1 }) as unknown as AgentInfo
const program = (id: string, name: string) => ({ id, command: { kind: 'Program', program: name, args: [] } }) as unknown as AgentProfile
const roster = (...agents: AgentInfo[]) => act(() => useAgentStore.setState({ agents, agentsLoaded: true }))

/** Until xterm has parsed what was written before. */
const parsed = () => act(() => new Promise<void>(resolve => (state.terminal as XTerm).write('', resolve)))
async function print(text: string): Promise<void> {
  state.onChunk!({ seq: state.seq++, tag: FRAME_TAG_TERMINAL_BYTES, bytes: new TextEncoder().encode(text) })
  await parsed()
}
async function phase(now: ViewPhase, epoch = 1): Promise<void> {
  act(() => state.onState!(now, now === 'live' ? { continuesConversation: false, epoch } : undefined))
  await parsed()
}
/** A slot of agent A whose replay (`output`) is drawn. */
async function mount(output = ''): Promise<ReturnType<typeof render>> {
  const view = render(<TerminalSlot viewId="v1" agentId={A} />)
  await act(async () => {})
  if (output) await print(output)
  await phase('live')
  state.sent = []
  return view
}
const textarea = () => document.querySelector<HTMLTextAreaElement>('.xterm textarea')!
function paste(text: string): Event {
  const e = new Event('paste', { bubbles: true, cancelable: true })
  Object.defineProperty(e, 'clipboardData', { value: { getData: (type: string) => (type === 'text/plain' ? text : '') } })
  act(() => void textarea().dispatchEvent(e))
  return e
}
const question = () => screen.queryByTestId('terminal-paste-overlay')
/** Presses the button; the next question then comes up as if no dialog had stood there just before (a dialog right after another holds its presses for 1 s). */
async function answer(name: 'confirm' | 'alternative' | 'cancel'): Promise<void> {
  await act(async () => void fireEvent.click(screen.getByTestId(`terminal-paste-${name}`)))
  expect(question()).toBeNull()
  resetModalCloseForTest()
}

beforeEach(() => {
  state.seq = 0
  state.sent = []
  state.refusal = null
  hidden.ids.clear()
  hidden.hide.mockClear()
  __resetKeyFailuresForTest()
  useAgentStore.setState({ agents: [row(A), row(B)], agentsLoaded: true, profiles: [] })
})
afterEach(() => {
  cleanup()
  delete document.documentElement.dataset.device
})

describe('a paste event', () => {
  it('is the rule\'s alone: xterm never sees it, and the text goes in cleaned', async () => {
    await mount()
    expect(paste('ls\x03\x1b[13;28;13;1;0;1_\n').defaultPrevented).toBe(true)
    expect(state.sent).toEqual([[A, 'ls[13;28;13;1;0;1_']])
  })

  it('goes in the bracket while the program has the mode on, several lines too', async () => {
    await mount(ON)
    paste('a\nb\x1b[201~')
    await print(OFF)
    paste('c')
    expect(state.sent).toEqual([
      [A, inBracket('a\rb\u{241b}[201~')],
      [A, 'c'],
    ])
    expect(question()).toBeNull()
  })

  it('without text tells the program by an empty bracket; from a phone nothing goes', async () => {
    await mount(ON)
    paste('')
    expect(state.sent).toEqual([[A, inBracket('')]])
    document.documentElement.dataset.device = 'phone'
    paste('')
    expect(state.sent).toHaveLength(1)
  })

  it('does nothing before the replay is parsed, and again while another one is awaited', async () => {
    render(<TerminalSlot viewId="v1" agentId={A} />)
    await act(async () => {})
    state.onChunk!({ seq: state.seq++, tag: FRAME_TAG_TERMINAL_BYTES, bytes: new TextEncoder().encode(ON) })
    paste('early')
    act(() => state.onState!('live'))
    paste('not parsed yet')
    await parsed()
    paste('now')
    await phase('buffering')
    paste('cut off')
    await phase('live')
    paste('back')
    expect(state.sent.map(([, text]) => text)).toEqual([inBracket('now'), inBracket('back')])
  })

  it('goes again once xterm takes writes again, when it was too full to say that the replay is parsed', async () => {
    const said = vi.spyOn(console, 'error').mockImplementation(() => {})
    await mount(ON)
    const full = vi.spyOn(state.terminal as XTerm, 'write').mockImplementation(() => {
      throw new Error('write data discarded, use flow control to avoid losing data')
    })
    act(() => state.onState!('live'))
    paste('lost')
    full.mockRestore()
    said.mockRestore()
    paste('asks whether it is parsed')
    await parsed()
    paste('goes')
    expect(state.sent).toEqual([[A, inBracket('goes')]])
  })

  it('does nothing for an agent that is gone', async () => {
    await mount()
    roster(row(A, 'Exited'), row(B))
    paste('x')
    expect(state.sent).toEqual([])
  })

  it('of a key a person unbound is dropped; the next one of anything else is not', async () => {
    const dispose = installKeybindings(fakeKeybindingsClient(keybindingsSnapshot(1, [{ key: 'shift+insert', area: 'terminal', command: null }])).client)
    try {
      await mount()
      const key = { key: 'Insert', code: 'Insert', shiftKey: true, bubbles: true, cancelable: true }
      const down = new KeyboardEvent('keydown', key)
      textarea().addEventListener('keydown', handleKeydown, { once: true })
      textarea().dispatchEvent(down)
      expect(paste('from the key').defaultPrevented).toBe(true)
      expect(state.sent).toEqual([])
      textarea().dispatchEvent(new KeyboardEvent('keyup', key))
      paste('from a middle click')
      expect(state.sent).toEqual([[A, 'from a middle click']])
    } finally {
      dispose()
    }
  })

  it('refused by the daemon is told, and typed text goes on being untold', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    await mount()
    state.refusal = new Error('input queue cap exceeded')
    act(() => (state.terminal as XTerm).input('typed'))
    await act(async () => {})
    expect(keyFailures()).toEqual([])
    paste('SECRET')
    await act(async () => {})
    expect(keyFailures()).toMatchObject([{ key: null, commandId: 'terminal.paste', message: 'input queue cap exceeded' }])
    expect(JSON.stringify(warn.mock.calls)).not.toContain('SECRET')
    warn.mockRestore()
  })
})

describe('the question about several lines', () => {
  it('shows the lines, [Paste] is the default, and nothing is sent before the answer; a further paste does nothing', async () => {
    await mount()
    textarea().focus()
    paste('one\ntwo\x07\nthree\nfour')
    expect(question()?.textContent).toContain('Are you sure you want to paste 4 lines of text into the terminal?')
    expect(question()?.textContent).toContain('one\ntwo\\x07\nthree\n…')
    expect(document.activeElement).toBe(screen.getByTestId('terminal-paste-confirm'))
    paste('five\nsix')
    paste('seven')
    expect(state.sent).toEqual([])
    await answer('confirm')
    expect(state.sent).toEqual([[A, 'one\rtwo\rthree\rfour']])
    expect(question()).toBeNull()
    expect(document.activeElement).toBe(textarea())
    expect(hidden.hide).not.toHaveBeenCalled()
  })

  it('as one line: the breaks go. Cancel: nothing goes, and the next paste asks again', async () => {
    await mount()
    paste('a\r\nb')
    await answer('alternative')
    expect(state.sent).toEqual([[A, 'ab']])
    paste('a\nb')
    await answer('cancel')
    expect(state.sent).toHaveLength(1)
    paste('c\nd')
    expect(question()).not.toBeNull()
  })

  it('"Do not ask me again" is kept by [Paste] only; hidden, several lines go in unasked', async () => {
    await mount()
    paste('a\nb')
    fireEvent.click(screen.getByTestId('terminal-paste-hide'))
    await answer('alternative')
    expect(hidden.hide).not.toHaveBeenCalled()
    paste('a\nb')
    fireEvent.click(screen.getByTestId('terminal-paste-hide'))
    await answer('confirm')
    expect(hidden.hide.mock.calls).toEqual([['terminal-paste']])
    state.sent = []
    hidden.ids.add('terminal-paste')
    paste('c\nd')
    await act(async () => {})
    expect(question()).toBeNull()
    expect(state.sent).toEqual([[A, 'c\rd']])
  })

  it('the program switched bracketed paste on meanwhile: the answer goes in the bracket', async () => {
    await mount()
    paste('a\nb')
    await print(ON)
    await answer('confirm')
    expect(state.sent).toEqual([[A, inBracket('a\rb')]])
  })

  it.each<[string, (view: ReturnType<typeof render>) => Promise<void>]>([
    ['ended', async () => roster(row(A, 'Exited'), row(B))],
    [
      'ended and started again',
      async () => {
        roster(row(A, 'Exited'), row(B))
        roster(row(A), row(B))
      },
    ],
    [
      'was started again unseen: another incarnation\'s replay came',
      async () => {
        act(() => state.onState!('buffering'))
        act(() => state.onReset!())
        await phase('live', 2)
      },
    ],
    [
      'gave its slot to another',
      async view => {
        view.rerender(<TerminalSlot viewId="v1" agentId={B} />)
        await act(async () => {})
        await phase('live')
      },
    ],
  ])('the agent %s meanwhile: the answer sends nothing to anybody', async (_what, change) => {
    const view = await mount()
    paste('a\nb')
    await change(view)
    state.sent = []
    await answer('confirm')
    expect(state.sent).toEqual([])
    expect(question()).toBeNull()
  })

  it('a clearing of the screen for another size of the same agent does not take the answer away', async () => {
    await mount()
    paste('a\nb')
    await phase('buffering')
    act(() => state.onReset!())
    await phase('live')
    await answer('confirm')
    expect(state.sent).toEqual([[A, 'a\rb']])
  })

  it('a reconnect of the same agent meanwhile does not take the answer away', async () => {
    await mount()
    paste('a\nb')
    await phase('buffering')
    await phase('live')
    await answer('confirm')
    expect(state.sent).toEqual([[A, 'a\rb']])
  })
})

describe('a text too long for the daemon', () => {
  const MB = 1024 * 1024

  it.each([
    ['one line', 'x'.repeat(2 * MB), ''],
    ['several lines, which are not asked about', 'x\n'.repeat(MB), ''],
    ['what is longer as it is sent: an ESC becomes three bytes in the bracket', '\x1b'.repeat(MB), ON],
    ['a character of three bytes', SYLLABLE.repeat(MB), ''],
  ])('%s: refused with the limit, and nothing is sent', async (_name, text, output) => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    await mount(output)
    paste(text)
    expect(question()).toBeNull()
    expect(state.sent).toEqual([])
    expect(keyFailures()).toMatchObject([{ key: null, commandId: 'terminal.paste', message: 'the text is over the limit of 2 MB' }])
    warn.mockRestore()
  })

  it('just under the limit it goes', async () => {
    await mount()
    paste('x'.repeat(2 * MB - 12))
    expect(state.sent.map(([, text]) => text.length)).toEqual([2 * MB - 12])
    expect(keyFailures()).toEqual([])
  })
})

describe('text a keyboard inserts by itself', () => {
  function insert(inputType: string, data: string | null): boolean {
    const e = new InputEvent('beforeinput', { inputType, data, bubbles: true, cancelable: true })
    act(() => void textarea().dispatchEvent(e))
    return !e.defaultPrevented
  }
  function compose(text: string): void {
    const field = textarea()
    act(() => {
      field.dispatchEvent(new CompositionEvent('compositionstart', { bubbles: true }))
      field.dispatchEvent(new InputEvent('beforeinput', { inputType: 'insertCompositionText', data: text, bubbles: true, cancelable: false }))
      field.value += text
      field.dispatchEvent(new CompositionEvent('compositionend', { data: text, bubbles: true }))
    })
  }

  it.each([
    ['insertFromPaste', 'ls', 'ls'],
    ['insertText', 'rm x\n', 'rm x'],
    ['insertText', 'a\x03b', 'ab'],
    ['insertReplacementText', 'a\x1b[201~', 'a[201~'],
  ])('%s of %j goes by the rule', async (type, data, sent) => {
    await mount()
    expect(insert(type, data)).toBe(false)
    expect(state.sent).toEqual([[A, sent]])
  })

  it('several lines are asked about', async () => {
    await mount()
    expect(insert('insertText', 'a\nb')).toBe(false)
    expect(state.sent).toEqual([])
    await answer('confirm')
    expect(state.sent).toEqual([[A, 'a\rb']])
  })

  it.each([
    ['insertText', 'a'],
    ['insertText', `${SYLLABLE}${SYLLABLE} 🙂`],
    ['insertText', '\n'],
    ['insertLineBreak', null],
    ['deleteContentBackward', null],
  ])('typing is left alone: %s %j', async (type, data) => {
    await mount()
    expect(insert(type, data)).toBe(true)
    expect(state.sent).toEqual([])
  })

  it('a composition: a syllable stays xterm\'s; one that ends with several lines is taken out of its field and asked about', async () => {
    await mount()
    compose(SYLLABLE)
    await act(() => new Promise(resolve => setTimeout(resolve, 0)))
    expect(textarea().value).toBe(SYLLABLE)
    expect(question()).toBeNull()
    expect(state.sent).toEqual([])
    // As xterm's timer does; the stand-in has none.
    act(() => (state.terminal as XTerm).input(SYLLABLE))
    compose('a\nb')
    expect(textarea().value).toBe(SYLLABLE)
    await answer('confirm')
    expect(state.sent).toEqual([
      [A, SYLLABLE],
      [A, 'a\rb'],
    ])
  })
})

describe('what the commands see of the terminal', () => {
  const terminal = () => terminalOf(textarea())!

  it.each([
    ['pwsh', true],
    ['C:\\Program Files\\PowerShell\\7\\pwsh.exe', true],
    ['PowerShell.exe', true],
    ['cmd.exe', false],
    ['C:/tools/pwsh-like/bash.exe', false],
  ])('%s answers Ctrl+V itself: %s', async (name, shell) => {
    await mount()
    expect(terminal().shellPastes()).toBe(false)
    useAgentStore.setState({ profiles: [program(B, 'pwsh'), program(A, name)] })
    expect(terminal().shellPastes()).toBe(shell)
    await print(ON)
    expect(terminal().shellPastes()).toBe(false)
  })

  it('Ctrl+V reaches PowerShell as 0x16; a paste event there pastes the text', async () => {
    useAgentStore.setState({ profiles: [program(A, 'pwsh')] })
    await mount()
    terminal().pasteByShell()
    paste('x')
    expect(state.sent).toEqual([
      [A, '\x16'],
      [A, 'x'],
    ])
    document.documentElement.dataset.device = 'phone'
    expect(terminal().shellPastes()).toBe(false)
  })

  it('a text of another way in (the menu) goes the same way, for the agent of the press only', async () => {
    const view = await mount()
    const target = terminal().pasteTarget()!
    act(() => terminal().paste('a\nb', target))
    await answer('confirm')
    expect(state.sent).toEqual([[A, 'a\rb']])
    view.rerender(<TerminalSlot viewId="v1" agentId={B} />)
    await act(async () => {})
    await phase('live')
    state.sent = []
    act(() => terminal().paste('late', target))
    expect(state.sent).toEqual([])
    view.unmount()
  })
})

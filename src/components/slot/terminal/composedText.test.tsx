// What an IME composed goes before a paste made right after it (ADR-0584): xterm sends a finished composition from a timer, and earlier only for a key it gets
//   itself, not for one the keymap took. The real xterm, opened: its composition, its textarea and its timer. How a browser orders the events of an IME is
//   measured outside this file.

import type { Terminal as XTerm } from '@xterm/xterm'
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import type { ReplayLiveInfo, ViewPhase } from '../../../api/agentClient'

class Observer {
  observe() {}
  unobserve() {}
  disconnect() {}
  takeRecords() {
    return []
  }
}

const state = vi.hoisted(() => ({ terminal: null as unknown, onState: null as ((s: ViewPhase, info?: ReplayLiveInfo) => void) | null, sent: [] as string[] }))
vi.mock('../../../api/clientFactory', () => ({
  agentClient: {
    subscribeOutput: vi.fn(async (_view: string, _agent: string, _onChunk: unknown, onState: (s: ViewPhase, info?: ReplayLiveInfo) => void) => {
      state.onState = onState
      return { unsubscribe: vi.fn() }
    }),
    writeStdin: vi.fn(async (_agent: string, bytes: Uint8Array) => void state.sent.push(new TextDecoder().decode(bytes))),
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

import type { AgentInfo, AgentProfile } from '../../../api/types'
import { fakeKeybindingsClient } from '../../../api/testing/fakeKeybindingsClient'
import { installKeybindings } from '../../../commands/keybindings'
import { __resetKeyFailuresForTest, keyFailures } from '../../../keymap/keyFailures'
import { registerDefaultKeybindings, __resetDefaultKeybindingsForTest } from '../../../keymap/rows'
import { terminalKeyRows } from '../../../commands/terminalCommands'
import { useAgentStore } from '../../../store/agentStore'
import { resetModalCloseForTest } from '../../ui/modalStack'
import TerminalSlot from '../TerminalSlot'
import { terminalOf } from './terminals'

// hangul-ok-begin
const HAN = '한'
const GEUL = '글'
const GEUL_BEGUN = 'ㄱ'
// hangul-ok-end
const timers = () => act(() => new Promise(resolve => setTimeout(resolve, 0)))
const field = () => document.querySelector<HTMLTextAreaElement>('.xterm textarea')!
let off = () => {}
let view: ReturnType<typeof render>

beforeEach(async () => {
  resetModalCloseForTest()
  __resetKeyFailuresForTest()
  vi.stubGlobal('ResizeObserver', Observer)
  vi.stubGlobal('IntersectionObserver', Observer)
  vi.stubGlobal('matchMedia', () => ({ matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} }))
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(null)
  __resetDefaultKeybindingsForTest()
  registerDefaultKeybindings(terminalKeyRows({ windows: true, mac: false, phone: false }))
  off = installKeybindings(fakeKeybindingsClient().client)
  useAgentStore.setState({
    agents: ['a', 'b'].map(id => ({ id, cwd: 'C:/x', status: { type: 'Running' }, cols: 80, rows: 24, epoch: 1 }) as unknown as AgentInfo),
    agentsLoaded: true,
    profiles: [{ id: 'a', command: { kind: 'Program', program: 'pwsh', args: [] } } as unknown as AgentProfile],
  })
  view = render(<TerminalSlot viewId="v1" agentId="a" />)
  await act(async () => {})
  replayed(1)
  await vi.waitFor(() => expect(terminalOf(field())!.pasteTarget()).not.toBeNull())
  state.sent = []
})
afterEach(async () => {
  off()
  // A test may leave a composition open. xterm then places its box again at every render, from a timer: run on a closed terminal it throws, outside any test.
  if (field() !== null) ime('compositionend', '')
  await timers()
  cleanup()
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

/** The replay of the agent's incarnation `epoch` ended. */
const replayed = (epoch: number) => act(() => state.onState!('live', { continuesConversation: false, epoch }))
const ime = (type: string, data: string) => void field().dispatchEvent(new CompositionEvent(type, { data, bubbles: true }))
function begin(text: string): void {
  ime('compositionstart', '')
  field().value += text
  ime('compositionupdate', text)
}
/** A syllable is composed and finished; xterm's timer to send it has not run. */
async function finish(syllable: string, atOnce = false): Promise<void> {
  begin(syllable)
  if (!atOnce) await timers()
  ime('compositionend', syllable)
  expect(state.sent).toEqual([])
}
function paste(text: string): void {
  const e = new Event('paste', { bubbles: true, cancelable: true })
  Object.defineProperty(e, 'clipboardData', { value: { getData: () => text } })
  act(() => void field().dispatchEvent(e))
}
const key = (letter: string, shiftKey = false) =>
  field().dispatchEvent(
    new KeyboardEvent('keydown', { key: shiftKey ? letter.toUpperCase() : letter, code: `Key${letter.toUpperCase()}`, keyCode: letter.toUpperCase().charCodeAt(0), ctrlKey: true, shiftKey, bubbles: true, cancelable: true }),
  )
const rightClick = () => void field().dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, button: 2 }))
async function selectOutput(): Promise<void> {
  const terminal = state.terminal as XTerm
  await act(() => new Promise<void>(resolve => terminal.write('output', resolve)))
  terminal.select(0, 0, 6)
  expect(terminalOf(field())!.selection()).toBe('output')
}

/** Space, which xterm gets: it sends the blank at the keypress. */
function space(): void {
  const of = { key: ' ', code: 'Space', bubbles: true, cancelable: true }
  field().dispatchEvent(new KeyboardEvent('keydown', { ...of, keyCode: 32 }))
  field().dispatchEvent(new KeyboardEvent('keypress', { ...of, keyCode: 32, charCode: 32 }))
}
/** What was sent, without the empty text xterm sends when a key ends a composition that is sent already. */
const sent = () => state.sent.filter(text => text !== '')

it('a paste right after a finished syllable comes after it, and the syllable is sent once', async () => {
  await finish(HAN)
  key('v', true)
  paste('pasted')
  expect(state.sent).toEqual([HAN, 'pasted'])
  await timers()
  expect(state.sent).toEqual([HAN, 'pasted'])
})

it('nor is a syllable lost whose events all came at once, as they do after the page was busy', async () => {
  await finish(HAN, true)
  key('v', true)
  paste('pasted')
  await timers()
  expect(state.sent).toEqual([HAN, 'pasted'])
})

it('several syllables that all wait go together, before the paste', async () => {
  await finish(HAN, true)
  await finish(GEUL, true)
  key('v', true)
  paste('pasted')
  await timers()
  expect(state.sent).toEqual([HAN + GEUL, 'pasted'])
})

it('so does the Ctrl+V that PowerShell answers itself', async () => {
  await finish(HAN)
  key('v')
  await timers()
  expect(state.sent).toEqual([HAN, '\x16'])
})

it('without a composition a paste sends nothing but its text', async () => {
  await finish(HAN)
  await timers()
  state.sent = []
  paste('pasted')
  await timers()
  expect(state.sent).toEqual(['pasted'])
})

it('a syllable is sent before the question about several lines is answered, and once', async () => {
  await finish(HAN, true)
  field().focus()
  paste('a\nb')
  expect(document.activeElement).toBe(screen.getByTestId('terminal-paste-confirm'))
  expect(state.sent).toEqual([HAN])
  await timers()
  await act(async () => void fireEvent.click(screen.getByTestId('terminal-paste-confirm')))
  await timers()
  expect(state.sent).toEqual([HAN, 'a\rb'])
})

it('so is one that is still composed when the question takes the focus', async () => {
  field().focus()
  begin(HAN)
  await timers()
  // The browser ends a composition before it tells the field that the focus is gone.
  window.addEventListener('blur', () => ime('compositionend', HAN), { capture: true, once: true })
  paste('a\nb')
  await timers()
  expect(state.sent).toEqual([HAN])
})

it('nor is a syllable lost by the right click that opens the menu with Paste', async () => {
  await finish(HAN)
  rightClick()
  paste('pasted')
  await timers()
  expect(state.sent).toEqual([HAN, 'pasted'])
})

// Without the keydown 229 that begins a composition and without the blank the browser then writes in the textarea: with both, xterm sends the blank twice.
it.each([
  ['after a pause', false],
  ['all at once', true],
])('a syllable goes once, before a blank and a paste, though xterm gets the keydown of Space before its timer: composed %s', async (_how, atOnce) => {
  await finish(HAN, atOnce)
  space()
  key('v', true)
  paste('pasted')
  await timers()
  expect(sent()).toEqual([HAN, ' ', 'pasted'])
})

it('a paste right after xterm\'s timer sent the syllable does not send it again', async () => {
  // Set after xterm's timer: the listener stands on the textarea behind xterm's.
  field().addEventListener('compositionend', () => setTimeout(() => paste('pasted'), 0), { once: true })
  await finish(HAN)
  await timers()
  expect(state.sent).toEqual([HAN, 'pasted'])
})

it('a syllable finished right after xterm\'s timer sent the one before goes before the paste too', async () => {
  const next = (): void => {
    begin(GEUL)
    ime('compositionend', GEUL)
  }
  field().addEventListener('compositionend', () => setTimeout(next, 0), { once: true })
  await finish(HAN)
  setTimeout(() => paste('pasted'), 0)
  await timers()
  await timers()
  expect(state.sent).toEqual([HAN, GEUL, 'pasted'])
})

it('a paste while the next syllable is composed goes after the finished one and sends no part of the other', async () => {
  await finish(HAN, true)
  begin(GEUL_BEGUN)
  paste('pasted')
  // The IME's text is not touched under it.
  expect(field().value).toBe(HAN + GEUL_BEGUN)
  await timers()
  field().value = HAN + GEUL
  ime('compositionupdate', GEUL)
  ime('compositionend', GEUL)
  await timers()
  expect(state.sent).toEqual([HAN, 'pasted', GEUL])
})

it('a paste is put off once only: it does not wait for the syllables that follow', async () => {
  await finish(HAN, true)
  begin(GEUL_BEGUN)
  setTimeout(() => {
    field().value = HAN + GEUL
    ime('compositionend', GEUL)
    begin(GEUL_BEGUN)
  }, 0)
  paste('pasted')
  await timers()
  await timers()
  expect(state.sent).toEqual([HAN, 'pasted', GEUL])
})

it('a paste that was put off ends with its terminal', async () => {
  await finish(HAN)
  ime('compositionstart', '')
  // Too long, so that it would be told.
  paste('x'.repeat(2 * 1024 * 1024))
  view.unmount()
  await timers()
  expect(keyFailures()).toEqual([])
})

it.each([
  ['Ctrl+C', () => key('c')],
  ['Ctrl+Shift+C', () => key('c', true)],
  ['Ctrl+Insert', () => field().dispatchEvent(new KeyboardEvent('keydown', { key: 'Insert', code: 'Insert', keyCode: 45, ctrlKey: true, bubbles: true, cancelable: true }))],
])('%s right after a syllable still copies what is selected, and the syllable goes once', async (_name, press) => {
  const writeText = vi.fn(async (_text: string) => {})
  vi.stubGlobal('navigator', Object.create(navigator, { clipboard: { value: { writeText } } }))
  await selectOutput()
  await finish(HAN)
  press()
  await timers()
  expect(writeText.mock.calls).toEqual([['output']])
  expect(state.sent).toEqual([HAN])
})

it('a right click right after a syllable leaves what is selected to the Copy of the menu, and the syllable goes once', async () => {
  await selectOutput()
  await finish(HAN)
  rightClick()
  expect(terminalOf(field())!.hasSelection()).toBe(true)
  await timers()
  expect(terminalOf(field())!.selection()).toBe('output')
  expect(state.sent).toEqual([HAN])
})

it.each([
  ['the slot shows another agent', () => view.rerender(<TerminalSlot viewId="v1" agentId="b" />)],
  ['the agent was started again', () => replayed(2)],
])('a syllable that waits goes to nobody else: %s', async (_what, change) => {
  await finish(HAN)
  change()
  await timers()
  expect(state.sent).toEqual([])
})

it('nor does one that waits while the next is composed', async () => {
  await finish(HAN, true)
  begin(GEUL_BEGUN)
  view.rerender(<TerminalSlot viewId="v1" agentId="b" />)
  await timers()
  expect(state.sent).toEqual([])
})

it('a syllable typed before the first replay of its agent has ended is not taken for another one\'s', async () => {
  view.rerender(<TerminalSlot viewId="v1" agentId="b" />)
  await act(async () => {})
  await finish(HAN)
  replayed(7)
  await timers()
  expect(state.sent).toEqual([HAN])
})

it('a syllable that waits is not lost when the focus goes while the next is composed', async () => {
  field().focus()
  await finish(HAN, true)
  begin(GEUL_BEGUN)
  field().blur()
  await timers()
  expect(state.sent).toEqual([HAN])
})

it('a syllable that was deleted before xterm sent it does not hide the next one', async () => {
  await finish(HAN)
  await timers()
  state.sent = []
  await finish(GEUL)
  field().value = ''
  await timers()
  await finish(HAN)
  paste('pasted')
  await timers()
  expect(state.sent).toEqual([HAN, 'pasted'])
})

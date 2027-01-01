// What an IME composed goes before a paste made after it, also when the syllable is still open at the key (ADR-0584): xterm sends a finished composition from
//   a timer, and earlier only for a key it gets itself, not for one the keymap took. The real xterm, opened: its composition, its textarea and its timer. How a
//   browser orders the events of an IME is measured outside this file.

import type { Terminal as XTerm } from '@xterm/xterm'
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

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

const hidden = vi.hoisted(() => ({ paste: false }))
vi.mock('../../../api/confirmHidden', async importOriginal => ({
  ...(await importOriginal<typeof import('../../../api/confirmHidden')>()),
  isConfirmHidden: () => hidden.paste,
}))

import type { TerminalInfo } from '../../../api/types'
import { fakeKeybindingsClient, keybindingsSnapshot } from '../../../api/testing/fakeKeybindingsClient'
import { installKeybindings } from '../../../commands/keybindings'
import { __resetKeyFailuresForTest, keyFailures } from '../../../keymap/keyFailures'
import { registerDefaultKeybindings, __resetDefaultKeybindingsForTest } from '../../../keymap/rows'
import { terminalKeyRows } from '../../../commands/terminalCommands'
import { useTerminalStore } from '../../../store/terminalStore'
import { resetModalCloseForTest } from '../../ui/modalStack'
import ShellTerminalSlot from '../ShellTerminalSlot'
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
  hidden.paste = false
  vi.stubGlobal('ResizeObserver', Observer)
  vi.stubGlobal('IntersectionObserver', Observer)
  vi.stubGlobal('matchMedia', () => ({ matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} }))
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(null)
  __resetDefaultKeybindingsForTest()
  registerDefaultKeybindings(terminalKeyRows({ windows: true, mac: false, phone: false }))
  off = installKeybindings(fakeKeybindingsClient().client)
  const running = (id: string): TerminalInfo => ({ id, shell: 'PowerShell', cwd: 'C:/x', cols: 80, rows: 24, opened_at: 0, state: { type: 'Running', epoch: 1 } })
  useTerminalStore.getState().setTerminals([running('a'), running('b')])
  view = render(<ShellTerminalSlot viewId="v1" terminalId="a" shell="PowerShell" />)
  await act(async () => {})
  replayed(1)
  // True only once a paste would reach the terminal, which is a PowerShell.
  await vi.waitFor(() => expect(terminalOf(field())!.shellPastes()).toBe(true))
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

it('nor is a syllable lost by the right click that opens the slot\'s menu', async () => {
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

it('a right click right after a syllable leaves what is selected, and the syllable goes once', async () => {
  await selectOutput()
  await finish(HAN)
  rightClick()
  expect(terminalOf(field())!.hasSelection()).toBe(true)
  await timers()
  expect(terminalOf(field())!.selection()).toBe('output')
  expect(state.sent).toEqual([HAN])
})

it.each([
  ['the slot shows another agent', () => view.rerender(<ShellTerminalSlot viewId="v1" terminalId="b" shell="PowerShell" />)],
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
  view.rerender(<ShellTerminalSlot viewId="v1" terminalId="b" shell="PowerShell" />)
  await timers()
  expect(state.sent).toEqual([])
})

it('a syllable typed before the first replay of its agent has ended is not taken for another one\'s', async () => {
  view.rerender(<ShellTerminalSlot viewId="v1" terminalId="b" shell="PowerShell" />)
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

/** The paste keys pressed while the IME still composes, with their own codes as headless Edge gives them (a key the IME takes itself has 229). */
const PASTE_KEYS: Record<string, KeyboardEventInit> = {
  'Ctrl+V': { key: 'v', code: 'KeyV', keyCode: 86, ctrlKey: true },
  'Ctrl+Shift+V': { key: 'V', code: 'KeyV', keyCode: 86, ctrlKey: true, shiftKey: true },
  'Shift+Insert': { key: 'Insert', code: 'Insert', keyCode: 45, shiftKey: true },
}
/** Presses it; the browser then pastes `text`, unless the page took that from it. */
function pressComposing(name: string, text: string): void {
  const e = new KeyboardEvent('keydown', { ...PASTE_KEYS[name], isComposing: true, bubbles: true, cancelable: true })
  field().dispatchEvent(e)
  if (!e.defaultPrevented) paste(text)
}

describe('a paste key while the syllable is still composed', () => {
  it.each(Object.keys(PASTE_KEYS))('%s: the syllable goes once when the IME has finished it, then the text', async name => {
    view.rerender(<ShellTerminalSlot viewId="v1" terminalId="a" shell="Cmd" />)
    begin(HAN)
    await timers()
    pressComposing(name, 'pasted')
    await timers()
    // The IME's text is not touched under it, and nothing overtakes it.
    expect(field().value).toBe(HAN)
    expect(state.sent).toEqual([])
    ime('compositionend', HAN)
    await timers()
    expect(state.sent).toEqual([HAN, 'pasted'])
  })

  it('the text goes after the syllable as the IME finished it, not as it stood at the key', async () => {
    begin(GEUL_BEGUN)
    await timers()
    pressComposing('Ctrl+Shift+V', 'pasted')
    field().value = GEUL
    ime('compositionupdate', GEUL)
    ime('compositionend', GEUL)
    begin(HAN)
    await timers()
    expect(state.sent).toEqual([GEUL, 'pasted'])
    ime('compositionend', HAN)
    await timers()
    expect(state.sent).toEqual([GEUL, 'pasted', HAN])
  })

  it('PowerShell gets the syllable and then the key it answers itself', async () => {
    begin(HAN)
    await timers()
    pressComposing('Ctrl+V', 'pasted')
    expect(state.sent).toEqual([])
    ime('compositionend', HAN)
    await timers()
    expect(state.sent).toEqual([HAN, '\x16'])
  })

  it('a syllable that still waits to be sent goes first', async () => {
    await finish(HAN, true)
    begin(GEUL)
    pressComposing('Ctrl+Shift+V', 'pasted')
    ime('compositionend', GEUL)
    await timers()
    expect(state.sent.join('|')).toBe(`${HAN}${GEUL}|pasted`)
  })

  it('several lines still ask, at once: the question ends the composition, and its answer comes after the syllable', async () => {
    field().focus()
    begin(HAN)
    await timers()
    // The browser ends a composition before it tells the field that the focus is gone.
    window.addEventListener('blur', () => ime('compositionend', HAN), { capture: true, once: true })
    pressComposing('Ctrl+Shift+V', 'a\nb')
    expect(document.activeElement).toBe(screen.getByTestId('terminal-paste-confirm'))
    await timers()
    expect(state.sent).toEqual([HAN])
    await act(async () => void fireEvent.click(screen.getByTestId('terminal-paste-confirm')))
    await timers()
    expect(state.sent).toEqual([HAN, 'a\rb'])
  })

  it('with that question hidden for good the lines wait for the syllable too', async () => {
    hidden.paste = true
    begin(HAN)
    await timers()
    pressComposing('Ctrl+Shift+V', 'a\nb')
    await timers()
    expect(state.sent).toEqual([])
    ime('compositionend', HAN)
    await timers()
    expect(state.sent).toEqual([HAN, 'a\rb'])
  })

  it.each([
    ['the text', 'Ctrl+Shift+V'],
    ["PowerShell's key", 'Ctrl+V'],
  ])('%s goes to nobody when the slot shows another agent before the syllable is finished', async (_what, name) => {
    begin(HAN)
    await timers()
    pressComposing(name, 'pasted')
    view.rerender(<ShellTerminalSlot viewId="v1" terminalId="b" shell="PowerShell" />)
    await act(async () => {})
    replayed(1)
    await timers()
    // The syllable itself is still being typed, now for the agent that is shown.
    ime('compositionend', '')
    await timers()
    expect(state.sent.filter(text => /pasted|\x16/.test(text))).toEqual([])
  })

  // xterm would send the syllable at the key and again when the IME ends it, and the browser pastes on these keys though no row has them.
  it.each([
    ['Ctrl+Shift+V', 'ctrl+shift+v'],
    ['Shift+Insert', 'shift+insert'],
  ])('%s that the person unbound pastes nothing, and the syllable goes once', async (name, unbound) => {
    off()
    off = installKeybindings(fakeKeybindingsClient(keybindingsSnapshot(1, [{ key: unbound, area: 'terminal', command: null }])).client)
    begin(HAN)
    await timers()
    pressComposing(name, 'pasted')
    await timers()
    expect(field().value).toBe(HAN)
    expect(state.sent).toEqual([])
    ime('compositionend', HAN)
    await timers()
    expect(state.sent).toEqual([HAN])
    // The next paste is not of that key.
    field().dispatchEvent(new KeyboardEvent('keyup', { ...PASTE_KEYS[name], bubbles: true }))
    paste('from elsewhere')
    expect(state.sent).toEqual([HAN, 'from elsewhere'])
  })

  it('a key the IME takes itself stays the IME\'s', async () => {
    begin(HAN)
    await timers()
    const e = new KeyboardEvent('keydown', { ...PASTE_KEYS['Ctrl+V'], key: 'Process', keyCode: 229, isComposing: true, bubbles: true, cancelable: true })
    field().dispatchEvent(e)
    expect(e.defaultPrevented).toBe(false)
    ime('compositionend', HAN)
    await timers()
    expect(state.sent).toEqual([HAN])
  })
})

// What an IME composed goes before a paste made right after it (ADR-0584): xterm sends a finished composition from a timer, and earlier only for a key it gets
//   itself, not for one the keymap took. The real xterm, opened: its composition, its textarea and its timer. How a browser orders the events of an IME is
//   measured outside this file.

import { act, cleanup, render } from '@testing-library/react'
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

const state = vi.hoisted(() => ({ onState: null as ((s: ViewPhase, info?: ReplayLiveInfo) => void) | null, sent: [] as string[] }))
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
import { registerDefaultKeybindings, __resetDefaultKeybindingsForTest } from '../../../keymap/rows'
import { terminalKeyRows } from '../../../commands/terminalCommands'
import { useAgentStore } from '../../../store/agentStore'
import TerminalSlot from '../TerminalSlot'
import { terminalOf } from './terminals'

// hangul-ok-begin
const HAN = '한'
const GEUL = '글'
// hangul-ok-end
const timers = () => act(() => new Promise(resolve => setTimeout(resolve, 0)))
const field = () => document.querySelector<HTMLTextAreaElement>('.xterm textarea')!
let off = () => {}

beforeEach(async () => {
  vi.stubGlobal('ResizeObserver', Observer)
  vi.stubGlobal('IntersectionObserver', Observer)
  vi.stubGlobal('matchMedia', () => ({ matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} }))
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(null)
  __resetDefaultKeybindingsForTest()
  registerDefaultKeybindings(terminalKeyRows({ windows: true, mac: false, phone: false }))
  off = installKeybindings(fakeKeybindingsClient().client)
  useAgentStore.setState({
    agents: [{ id: 'a', cwd: 'C:/x', status: { type: 'Running' }, cols: 80, rows: 24, epoch: 1 } as unknown as AgentInfo],
    agentsLoaded: true,
    profiles: [{ id: 'a', command: { kind: 'Program', program: 'pwsh', args: [] } } as unknown as AgentProfile],
  })
  render(<TerminalSlot viewId="v1" agentId="a" />)
  await act(async () => {})
  act(() => state.onState!('live', { continuesConversation: false, epoch: 1 }))
  await vi.waitFor(() => expect(terminalOf(field())!.pasteTarget()).not.toBeNull())
  state.sent = []
})
afterEach(() => {
  off()
  cleanup()
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

/** A syllable is composed and finished; xterm's timer to send it has not run. */
async function finish(syllable: string, atOnce = false): Promise<void> {
  const send = (type: string) => field().dispatchEvent(new CompositionEvent(type, { data: syllable, bubbles: true }))
  send('compositionstart')
  field().value += syllable
  send('compositionupdate')
  if (!atOnce) await timers()
  send('compositionend')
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

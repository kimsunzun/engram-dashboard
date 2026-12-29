// Copy and Paste in the menu of a terminal's slot (ADR-0584 decision 7), from the press on the terminal to the bytes for its agent: the real slot, menu, commands
//   and paste rule. xterm is not opened (jsdom draws nothing): its input and modes are the real ones, its element and its selection a stand-in.

import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { ReplayLiveInfo, ViewPhase } from '../../api/agentClient'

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
  selected: '',
  clipboard: (): Promise<string> => Promise.resolve(''),
  onState: null as ((s: ViewPhase, info?: ReplayLiveInfo) => void) | null,
  sent: [] as [agent: string, text: string][],
}))
vi.mock('@tauri-apps/api/core', async importOriginal => ({
  ...(await importOriginal<typeof import('@tauri-apps/api/core')>()),
  invoke: async (command: string) => (command === 'plugin:clipboard-manager|read_text' ? state.clipboard() : undefined),
}))
vi.mock('../../api/clientFactory', () => ({
  agentClient: {
    subscribeOutput: vi.fn(async (_view: string, _agent: string, _onChunk: unknown, onState: (s: ViewPhase, info?: ReplayLiveInfo) => void) => {
      state.onState = onState
      return { unsubscribe: vi.fn() }
    }),
    writeStdin: vi.fn(async (agent: string, bytes: Uint8Array) => void state.sent.push([agent, new TextDecoder().decode(bytes)])),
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
      open(parent: HTMLElement): void {
        const root = parent.appendChild(document.createElement('div'))
        root.className = 'xterm'
        const field = root.appendChild(document.createElement('textarea'))
        // As xterm does on a right press.
        root.addEventListener('contextmenu', () => field.focus())
      }
      hasSelection = () => state.selected !== ''
      getSelection = () => state.selected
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
vi.mock('../slot/DomSlot', () => ({ default: () => <div data-testid="dom-slot" /> }))
vi.mock('../slot/RichSlot', () => ({ default: () => <div data-testid="rich-slot" /> }))

import type { AgentInfo } from '../../api/types'
import { longPress, mainPointer } from '../../device/testing/finger'
import { fakeKeybindingsClient } from '../../api/testing/fakeKeybindingsClient'
import '../../commands/contributions'
import { installKeybindings } from '../../commands/keybindings'
import { __resetDefaultKeybindingsForTest, defaultKeyRows, registerDefaultKeybindings, type DefaultRowInput } from '../../keymap/rows'
import { terminalKeyRows } from '../../commands/terminalCommands'
import { useAgentStore } from '../../store/agentStore'
import { useViewStore } from '../../store/viewStore'
import ViewLayoutRenderer from './ViewLayoutRenderer'

const agent = (id: string, structured = false) =>
  ({
    id,
    name: id,
    cwd: '/tmp',
    status: { type: 'Running' },
    cols: 80,
    rows: 24,
    epoch: 1,
    capabilities: { output: { terminal_bytes: !structured, structured } },
  }) as unknown as AgentInfo
const slot = (agentId: string) => (
  <div data-view-id="v1">
    <ViewLayoutRenderer node={{ type: 'slot', id: 's1', content: { type: 'agent', agent_id: agentId } }} focusedSlotId="s1" viewIdOverride="v1" />
  </div>
)
const settled = () => act(() => new Promise(resolve => setTimeout(resolve, 5)))
const live = async (): Promise<void> => {
  act(() => state.onState!('live', { continuesConversation: false, epoch: 1 }))
  await settled()
}
const input = () => document.querySelector<HTMLTextAreaElement>('.xterm textarea')!
const row = (id: string) => document.querySelector(`[data-slot-menu-item="${id}"]`)
const rows = () => [...document.querySelectorAll('[data-slot-menu-item], [data-slot-menu-container]')].map(el => el.getAttribute('data-slot-menu-item') ?? 'container')
const dimmed = (id: string) => row(id)!.getAttribute('aria-disabled') === 'true'
const writeText = vi.fn(async (_text: string) => {})
let off = () => {}

async function open(agentId = 'a'): Promise<ReturnType<typeof render>> {
  const view = render(slot(agentId))
  await settled()
  if (state.onState) await live()
  state.sent = []
  return view
}
function press(): void {
  act(() => input()?.focus())
  fireEvent.contextMenu(input() ?? document.querySelector('[data-slot-id="s1"]')!, { clientX: 5, clientY: 5 })
}
async function choose(id: string): Promise<void> {
  fireEvent.click(row(id)!)
  await settled()
}

beforeEach(() => {
  Object.assign(state, { selected: '', clipboard: async () => 'text', onState: null, sent: [] })
  writeText.mockClear()
  Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText } })
  const others = defaultKeyRows().filter(r => r.command !== null && !r.command.startsWith('terminal.'))
  __resetDefaultKeybindingsForTest()
  registerDefaultKeybindings(others.map(({ key, area, command, args }) => ({ key, area, command, args }) as DefaultRowInput))
  registerDefaultKeybindings(terminalKeyRows({ windows: true, mac: false, phone: false }))
  off = installKeybindings(fakeKeybindingsClient().client)
  useViewStore.setState({ renderModeOverride: {} })
  useAgentStore.setState({ agents: [agent('a'), agent('b'), agent('chat', true)], agentsLoaded: true, profiles: [], profilesLoaded: true })
})
afterEach(() => {
  off()
  cleanup()
  Reflect.deleteProperty(navigator, 'clipboard')
  vi.unstubAllGlobals()
})

describe('what the menu offers', () => {
  it('a terminal: Copy and Paste first, in a group of their own, with their keys', async () => {
    await open()
    press()
    expect(rows().slice(0, 2)).toEqual(['terminal.copy', 'terminal.paste'])
    const separators = [...screen.getByRole('menu').children].map(el => el.querySelector('[role="separator"]') !== null)
    expect(separators.slice(0, 3)).toEqual([false, false, true])
    expect(row('terminal.copy')!.textContent).toBe('CopyCtrl+Shift+C')
    expect(row('terminal.paste')!.textContent).toBe('PasteCtrl+V')
  })

  it('a chat and the DOM view of a terminal have neither', async () => {
    const view = await open('chat')
    press()
    expect(screen.getByTestId('rich-slot')).toBeTruthy()
    expect(rows().filter(id => id.startsWith('terminal.'))).toEqual([])
    view.unmount()
    useViewStore.setState({ renderModeOverride: { s1: 'dom' } })
    render(slot('a'))
    fireEvent.contextMenu(screen.getByTestId('dom-slot'))
    expect(rows().length).toBeGreaterThan(0)
    expect(rows().filter(id => id.startsWith('terminal.'))).toEqual([])
  })

  it('Copy is dimmed without a selection, Paste while the input is off; each opening looks again', async () => {
    await open()
    press()
    expect([dimmed('terminal.copy'), dimmed('terminal.paste')]).toEqual([true, false])
    fireEvent.keyDown(screen.getByRole('menu'), { key: 'Escape' })
    state.selected = 'x'
    act(() => useAgentStore.setState({ agents: [{ ...agent('a'), status: { type: 'Exited' } } as unknown as AgentInfo] }))
    press()
    expect([dimmed('terminal.copy'), dimmed('terminal.paste')]).toEqual([false, true])
  })
})

describe('what the entries do, and the focus after them', () => {
  it('Copy: the selected text; Esc: nothing. The focus is in the terminal after both', async () => {
    state.selected = 'picked'
    await open()
    press()
    expect(document.activeElement).not.toBe(input())
    await choose('terminal.copy')
    expect(writeText.mock.calls).toEqual([['picked']])
    expect(document.activeElement).toBe(input())
    press()
    fireEvent.keyDown(screen.getByRole('menu'), { key: 'Escape' })
    expect(screen.queryByRole('menu')).toBeNull()
    expect(document.activeElement).toBe(input())
  })

  it('Paste: the clipboard by the paste rule', async () => {
    state.clipboard = async () => 'ls\x03\n'
    await open()
    press()
    await choose('terminal.paste')
    expect(state.sent).toEqual([['a', 'ls']])
    expect(document.activeElement).toBe(input())
  })

  it('Paste of several lines asks, and the focus comes back after the answer', async () => {
    state.clipboard = async () => 'a\nb'
    await open()
    press()
    await choose('terminal.paste')
    expect(state.sent).toEqual([])
    await act(async () => void fireEvent.click(screen.getByTestId('terminal-paste-confirm')))
    expect(state.sent).toEqual([['a', 'a\rb']])
    expect(document.activeElement).toBe(input())
  })

  it('by a finger the terminal gets the focus from none of it: that would bring the keyboard up', async () => {
    mainPointer('finger')
    state.clipboard = async () => 'a\nb'
    await open()
    longPress(input().parentElement!)
    expect(rows().slice(0, 2)).toEqual(['terminal.copy', 'terminal.paste'])
    await choose('terminal.paste')
    expect(document.activeElement).not.toBe(input())
    await act(async () => void fireEvent.click(screen.getByTestId('terminal-paste-confirm')))
    expect(state.sent).toEqual([['a', 'a\rb']])
    expect(document.activeElement).not.toBe(input())
  })

  it('the slot shows another agent when the clipboard is read: nobody gets the text', async () => {
    let answer = (_text: string) => {}
    state.clipboard = () => new Promise(resolve => (answer = resolve))
    const view = await open()
    press()
    await choose('terminal.paste')
    view.rerender(slot('b'))
    await settled()
    await live()
    state.sent = []
    answer('text')
    await settled()
    expect(state.sent).toEqual([])
  })
})

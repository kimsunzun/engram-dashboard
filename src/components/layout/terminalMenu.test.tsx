// The menu of a terminal's slot (ADR-0597): Engram's own entries and no copy or paste, and what the press that opens it leaves alone - the selection, the
//   program and the focus. The real slot, menu and commands. xterm is not opened (jsdom draws nothing): its element and its selection are a stand-in.

import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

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
  cleared: 0,
  onState: null as ((s: ViewPhase, info?: ReplayLiveInfo) => void) | null,
  sent: [] as [agent: string, text: string][],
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
      clearSelection = () => void state.cleared++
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
const rows = () => [...document.querySelectorAll('[data-slot-menu-item], [data-slot-menu-container]')].map(el => el.getAttribute('data-slot-menu-item') ?? 'container')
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

beforeEach(() => {
  Object.assign(state, { selected: '', cleared: 0, onState: null, sent: [] })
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
  vi.unstubAllGlobals()
})

it("holds Engram's own entries and nothing that copies or pastes, the same as for a chat, with a selection and without", async () => {
  const view = await open()
  press()
  const without = rows()
  expect(without).toContain('slot.close')
  expect(without.filter(id => id.startsWith('terminal.'))).toEqual([])
  expect(screen.getByRole('menu').textContent).not.toMatch(/Copy|Paste/)
  fireEvent.keyDown(screen.getByRole('menu'), { key: 'Escape' })
  state.selected = 'picked'
  press()
  expect(rows()).toEqual(without)
  view.unmount()
  await open('chat')
  press()
  expect(screen.getByTestId('rich-slot')).toBeTruthy()
  expect(rows()).toEqual(without)
})

it('the press that opens it changes no selection and sends the program nothing; Esc gives the focus back to the terminal', async () => {
  state.selected = 'picked'
  await open()
  press()
  expect(screen.getByRole('menu')).toBeTruthy()
  expect(document.activeElement).not.toBe(input())
  fireEvent.keyDown(screen.getByRole('menu'), { key: 'Escape' })
  await settled()
  expect(screen.queryByRole('menu')).toBeNull()
  expect(document.activeElement).toBe(input())
  expect(state.cleared).toBe(0)
  expect(state.sent).toEqual([])
})

it('by a finger the terminal gets the focus neither with it nor after it: that would bring the keyboard up', async () => {
  mainPointer('finger')
  await open()
  longPress(input().parentElement!)
  expect(screen.getByRole('menu')).toBeTruthy()
  expect(document.activeElement).not.toBe(input())
  fireEvent.keyDown(screen.getByRole('menu'), { key: 'Escape' })
  await settled()
  expect(screen.queryByRole('menu')).toBeNull()
  expect(document.activeElement).not.toBe(input())
})

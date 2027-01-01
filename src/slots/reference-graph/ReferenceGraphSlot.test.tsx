import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { LibraryReferenceGraphOk } from '../../api/busTypes'
import type { KeybindingsClient, KeybindingsSnapshot } from '../../api/keybindingsClient'
import { installKeybindings } from '../../commands/keybindings'
// ADR-0505: registers `referenceGraph.activateNode` / `referenceGraph.focusNode` and their default rows.
import '../../commands/referenceGraphCommands'
// ADR-0530: registers `popup.close` and its Esc rows, which close the node menu where a keymap is installed.
import '../../keymap/coreBindings'
import { setLanguage, t } from '../../i18n'
import { giveLabelsABox } from './testing/edgeLabelBox'
import { edge, node, sampleReply } from './testing/graphFixtures'

// ── Fake agentClient: the slot's only way to the daemon ──
const fake = vi.hoisted(() => {
  const library = new Set<() => void>()
  return {
    library,
    busCommand: vi.fn(),
    emitLibraryChanged: () => {
      for (const cb of library) cb()
    },
  }
})

vi.mock('../../api/clientFactory', () => ({
  agentClient: {
    connectionState: 'connected',
    busCommand: (...args: unknown[]) => fake.busCommand(...args),
    onLibraryChanged: (cb: () => void) => {
      fake.library.add(cb)
      return () => fake.library.delete(cb)
    },
    onAgentListUpdated: () => () => {},
    onProfileListUpdated: () => () => {},
    onConnectionStateChange: () => () => {},
  },
}))

// ── Fake show channel: the slot's only way to the shell's memory of the graph viewers. Like the shell, it hands a queued
//   request only to a registered instance, once each, until a report names it as applied; it keeps the view of a registered instance's
//   last report. The listener is ready only when `listening` resolves. ──
const channel = vi.hoisted(() => {
  const state = {
    requests: new Map<string, () => void>(),
    registered: new Set<string>(),
    queued: [] as unknown[],
    pending: null as { show: { id: number; request: unknown }; takenBy: string } | null,
    requests_made: 0,
    kept: new Map<string, string>(),
    listening: Promise.resolve() as Promise<void>,
  }
  return {
    state,
    register: vi.fn(async (slot: string, instance: string) => {
      state.registered.add(`${slot}:${instance}`)
      return state.kept.get(slot) ?? null
    }),
    unregister: vi.fn(async (slot: string, instance: string) => {
      state.registered.delete(`${slot}:${instance}`)
    }),
    touch: vi.fn(async () => {}),
    take: vi.fn(async (slot: string, instance: string) => {
      if (!state.registered.has(`${slot}:${instance}`)) return null
      if (state.queued.length > 0) {
        state.pending = { show: { id: ++state.requests_made, request: state.queued.shift() }, takenBy: '' }
      }
      if (state.pending === null || state.pending.takenBy === instance) return null
      state.pending.takenBy = instance
      return state.pending.show
    }),
    report: vi.fn(async (slot: string, instance: string, view: string, applied: number | null) => {
      if (!state.registered.has(`${slot}:${instance}`)) return
      state.kept.set(slot, view)
      if (state.pending?.show.id === applied) state.pending = null
    }),
    onRequest: vi.fn((slot: string, cb: () => void) => {
      state.requests.set(slot, cb)
      return { ready: state.listening, off: () => state.requests.delete(slot) }
    }),
  }
})

vi.mock('./showChannel', async importOriginal => ({
  ...(await importOriginal<typeof import('./showChannel')>()),
  graphShowChannel: channel,
}))

/** The view state after the last action, `fitted` with it: nothing on the page shows it. */
const state = vi.hoisted(() => ({ last: null as { fitted: boolean } | null }))
vi.mock('./viewState', async importOriginal => {
  const real = await importOriginal<typeof import('./viewState')>()
  return { ...real, viewReducer: (...given: Parameters<typeof real.viewReducer>) => (state.last = real.viewReducer(...given)) }
})

// ── Fake shell screen commands: "Go to location" (libraryView.reveal) and the agent link (show_agent_place) ──
const screenCmd = vi.hoisted(() => ({
  run: vi.fn(async (_name: string, _args: unknown): Promise<unknown> => ({})),
  agentPlace: vi.fn(async (_agentId: string): Promise<string> => 'none'),
}))
vi.mock('../../api/libraryScreenCommand', () => ({
  runLibraryScreenCommand: (name: string, args: unknown) => screenCmd.run(name, args),
}))
vi.mock('../../api/agentPlace', () => ({ showAgentPlace: (agentId: string) => screenCmd.agentPlace(agentId) }))

import { isMenuKey } from '../../lib/contextMenuKey'
import { MINIMAP_SIZE } from './anchor'
import ReferenceGraphSlot from './ReferenceGraphSlot'

/** The frames asked for and not yet run. */
const due = new Set<number>()
const frames = vi.fn((cb: FrameRequestCallback) => {
  const id = Number(
    setTimeout(() => {
      due.delete(id)
      cb(performance.now() + 1000)
    }, 0),
  )
  due.add(id)
  return id
})

/** jsdom's frame times are not on the clock of `performance.now()`. With this every frame the slot asks for comes at once and after the end of the move. */
function useEndFrames() {
  due.clear()
  vi.stubGlobal('requestAnimationFrame', frames)
  vi.stubGlobal('cancelAnimationFrame', (id: number) => {
    due.delete(id)
    clearTimeout(id)
  })
}

/** jsdom has no canvas: every character is 0.6 of the font's size wide. */
function fakeCanvas() {
  return {
    font: '',
    measureText(text: string) {
      return { width: text.length * 0.6 * parseFloat(this.font.split(' ')[1]) }
    },
  }
}

class FakeObserver {
  observe() {}
  unobserve() {}
  disconnect() {}
}

beforeEach(() => {
  vi.stubGlobal('ResizeObserver', FakeObserver)
  vi.stubGlobal('IntersectionObserver', FakeObserver)
  // React Flow reads the viewport transform through DOMMatrixReadOnly, which jsdom lacks.
  vi.stubGlobal(
    'DOMMatrixReadOnly',
    class {
      m22 = 1
      constructor(_t?: string) {}
    },
  )
  giveLabelsABox()
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockImplementation((() => fakeCanvas()) as never)
  fake.busCommand.mockReset()
  fake.library.clear()
  channel.state.requests.clear()
  channel.state.registered.clear()
  channel.state.queued.length = 0
  channel.state.pending = null
  channel.state.kept.clear()
  channel.state.listening = Promise.resolve()
  for (const fn of [channel.register, channel.unregister, channel.touch, channel.onRequest, channel.take, channel.report]) fn.mockClear()
  screenCmd.run.mockReset()
  screenCmd.run.mockResolvedValue({})
  screenCmd.agentPlace.mockReset()
  screenCmd.agentPlace.mockResolvedValue('none')
})

// ADR-0505: keys on a node are keymap rows — the window listener is installed as in the app; `userRows` = the file's rows.
let userRows: KeybindingsSnapshot | null = null
const keymapClient: KeybindingsClient = {
  snapshot: () => userRows,
  subscribe: () => () => {},
  write: () => Promise.reject(new Error('not in this test')),
  pull: () => Promise.reject(new Error('not in this test')),
  install: () => () => {},
}
let disposeKeymap: (() => void) | null = null
beforeEach(() => {
  userRows = null
  disposeKeymap = installKeybindings(keymapClient)
})

afterEach(() => {
  disposeKeymap?.()
  disposeKeymap = null
  cleanup()
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

function graphOnce(reply: LibraryReferenceGraphOk) {
  fake.busCommand.mockImplementation(async (name: string) => {
    if (name === 'library.referenceGraph') return reply
    if (name === 'library.refresh') return { changed: 0, problems: [], no_kind: [], skipped_links: [], errors: [] }
    throw new Error(`unexpected command ${name}`)
  })
}

const nodeEl = (id: string) =>
  [...document.querySelectorAll<HTMLElement>('[data-graph-node]')].find(el => el.dataset.graphNode === id) ?? null

describe('ReferenceGraphSlot (render smoke, fake client)', () => {
  it('the loading and empty-graph status lines carry the shared status-text class', async () => {
    graphOnce({ ...sampleReply(), nodes: [], edges: [] })
    render(<ReferenceGraphSlot slotId="slot-1" />)
    const loading = document.querySelector<HTMLElement>('.rg-status')
    expect(loading?.textContent).toBe('Loading…')
    expect(loading!.classList.contains('engram-status-text')).toBe(true)
    await waitFor(() => expect(document.querySelector('.rg-status')?.textContent).toBe('The graph is empty.'))
    expect(document.querySelector('.rg-status')!.classList.contains('engram-status-text')).toBe(true)
  })

  it('fetches the graph and draws every node with the toolbar', async () => {
    graphOnce(sampleReply())
    render(<ReferenceGraphSlot slotId="slot-1" />)
    expect(screen.getByRole('toolbar', { name: 'Reference graph tools' })).toBeTruthy()
    await waitFor(() => expect(nodeEl('lib/p1.preset.yaml')).not.toBeNull())
    for (const n of sampleReply().nodes) expect(nodeEl(n.id)).not.toBeNull()
    expect(fake.busCommand).toHaveBeenCalledWith('library.referenceGraph', {})
    for (const label of ['Agent', 'Preset', 'Instructions', 'Skill', 'Hook', 'Settings', 'Folder', 'Unused']) {
      expect(screen.getByRole('button', { name: label }).getAttribute('aria-pressed')).toBe('true')
    }
    expect(screen.getByRole('searchbox', { name: 'Search by name' })).toBeTruthy()
  })

  // A9: the fits keep exactly MINIMAP_SIZE clear (anchor.ts) — React Flow's own default box is 200×150.
  it('draws the minimap at the size the fits reserve', async () => {
    graphOnce(sampleReply())
    render(<ReferenceGraphSlot slotId="slot-1" />)
    await waitFor(() => expect(document.querySelector('.react-flow__minimap')).not.toBeNull())
    const minimap = document.querySelector<HTMLElement>('.react-flow__minimap')!
    expect(minimap.style.width).toBe(`${MINIMAP_SIZE.width}px`)
    expect(minimap.style.height).toBe(`${MINIMAP_SIZE.height}px`)
  })

  it('marks a node holding a problem and a node in an unusable mount', async () => {
    const reply = sampleReply()
    reply.nodes.push(node('lib/gone.md', 'Missing'))
    reply.nodes.push(node('down/x.md', 'Instruction', { mount: 'down', problem: { code: 'library-unavailable', args: { mount: 'down', message: 'm' } } }))
    reply.edges.push({ from: 'lib/p2.preset.yaml', to: 'lib/gone.md', via: 'item', problem: { code: 'not-found', args: {} } })
    reply.unavailable = [{ mount: 'down', state: 'missing', why: 'gone' }]
    graphOnce(reply)
    render(<ReferenceGraphSlot slotId="slot-1" />)
    await waitFor(() => expect(nodeEl('lib/p2.preset.yaml')).not.toBeNull())
    expect(nodeEl('lib/p2.preset.yaml')!.querySelector('[data-problem-badge]')).not.toBeNull()
    expect(nodeEl('lib/p1.preset.yaml')!.querySelector('[data-problem-badge]')).toBeNull()
    expect(nodeEl('down/x.md')!.textContent).toContain('Mount missing')
    expect(nodeEl('down/x.md')!.querySelector('[data-problem-badge]')).toBeNull()
  })

  it('a click dims the nodes that are not direct neighbours', async () => {
    graphOnce(sampleReply())
    render(<ReferenceGraphSlot slotId="slot-1" />)
    await waitFor(() => expect(nodeEl('lib/p1.preset.yaml')).not.toBeNull())
    fireEvent.click(nodeEl('lib/p1.preset.yaml')!)
    await waitFor(() => expect(nodeEl('lib/hooks/h1')!.dataset.dimmed).toBe('true'))
    expect(nodeEl('lib/p1.preset.yaml')!.dataset.selected).toBe('true')
    expect(nodeEl('agent:alpha')!.dataset.dimmed).toBe('false')
  })

  it('keyboard on a focused node: Enter selects, Space and Shift+Enter enter focus mode', async () => {
    graphOnce(sampleReply())
    render(<ReferenceGraphSlot slotId="slot-1" />)
    await waitFor(() => expect(nodeEl('lib/p1.preset.yaml')).not.toBeNull())
    const wrapper = (id: string) => nodeEl(id)!.closest('.react-flow__node') as HTMLElement
    expect(wrapper('lib/p1.preset.yaml').getAttribute('role')).toBe('button')
    fireEvent.keyDown(wrapper('lib/p1.preset.yaml'), { key: 'Enter' })
    await waitFor(() => expect(nodeEl('lib/p1.preset.yaml')!.dataset.selected).toBe('true'))
    expect(document.querySelector('[data-focus-chip]')).toBeNull()
    fireEvent.keyDown(wrapper('lib/nested.preset.yaml'), { key: ' ' })
    await waitFor(() => expect(document.querySelector('[data-focus-chip]')?.textContent).toContain('nested'))
    fireEvent.click(document.querySelector('[data-focus-chip]')!)
    await waitFor(() => expect(document.querySelector('[data-focus-chip]')).toBeNull())
    fireEvent.keyDown(wrapper('lib/hooks/h1'), { key: 'Enter', shiftKey: true })
    await waitFor(() => expect(document.querySelector('[data-focus-chip]')?.textContent).toContain('h1'))
  })

  it('Refresh sends library.refresh and nothing but the two read commands is ever sent', async () => {
    graphOnce(sampleReply())
    render(<ReferenceGraphSlot slotId="slot-1" />)
    await waitFor(() => expect(nodeEl('agent:alpha')).not.toBeNull())
    fireEvent.click(screen.getByRole('button', { name: 'Refresh' }))
    await waitFor(() => expect(fake.busCommand).toHaveBeenCalledWith('library.refresh', {}))
    const names = new Set(fake.busCommand.mock.calls.map(c => c[0]))
    expect([...names].sort()).toEqual(['library.referenceGraph', 'library.refresh'])
  })

  it('a rev-only update flashes the node and keeps its position', async () => {
    graphOnce(sampleReply())
    render(<ReferenceGraphSlot slotId="slot-1" />)
    await waitFor(() => expect(nodeEl('lib/CLAUDE.md')).not.toBeNull())
    const wrapper = () => nodeEl('lib/CLAUDE.md')!.closest('.react-flow__node') as HTMLElement
    const before = wrapper().style.transform
    expect(nodeEl('lib/CLAUDE.md')!.querySelector('[data-flash]')).toBeNull()
    const next = sampleReply()
    next.nodes = next.nodes.map(n => (n.id === 'lib/CLAUDE.md' ? { ...n, rev: 'r2' } : n))
    graphOnce(next)
    await act(async () => fake.emitLibraryChanged())
    await waitFor(() => expect(nodeEl('lib/CLAUDE.md')!.querySelector('[data-flash]')).not.toBeNull())
    expect(wrapper().style.transform).toBe(before)
    expect(nodeEl('lib/p1.preset.yaml')!.querySelector('[data-flash]')).toBeNull()
  })

  it('keeps the last graph under an error banner when a re-fetch fails twice', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    graphOnce(sampleReply())
    render(<ReferenceGraphSlot slotId="slot-1" />)
    await waitFor(() => expect(nodeEl('agent:alpha')).not.toBeNull())
    const before = fake.busCommand.mock.calls.length
    fake.busCommand.mockRejectedValue(new Error('CONFLICT: library-unavailable'))
    await act(async () => fake.emitLibraryChanged())
    const alert = await screen.findByRole('alert')
    expect(fake.busCommand.mock.calls.slice(before).map(c => c[0])).toEqual(['library.referenceGraph', 'library.referenceGraph'])
    expect(alert.textContent).toContain('CONFLICT: library-unavailable')
    expect(nodeEl('agent:alpha')).not.toBeNull()
  })

  it('a tooltip with more problem lines than its cap says how many it left out', async () => {
    const reply = sampleReply()
    for (let i = 0; i < 10; i++) {
      reply.nodes.push(node(`lib/gone${i}.md`, 'Missing'))
      reply.edges.push({ from: 'lib/p2.preset.yaml', to: `lib/gone${i}.md`, via: 'item', problem: { code: 'not-found', args: {} } })
    }
    graphOnce(reply)
    render(<ReferenceGraphSlot slotId="slot-1" />)
    await waitFor(() => expect(nodeEl('lib/p2.preset.yaml')).not.toBeNull())
    fireEvent.mouseEnter(nodeEl('lib/p2.preset.yaml')!.closest('.react-flow__node')!, { clientX: 10, clientY: 10 })
    const tip = await screen.findByRole('tooltip')
    expect(tip.querySelectorAll('.rg-popup-problem')).toHaveLength(8)
    expect(tip.textContent).toContain('+2 more')
  })

  it('shows a node tooltip in the document body, outside the slot', async () => {
    graphOnce(sampleReply())
    const { container } = render(<ReferenceGraphSlot slotId="slot-1" />)
    await waitFor(() => expect(nodeEl('lib/CLAUDE.md')).not.toBeNull())
    fireEvent.mouseEnter(nodeEl('lib/CLAUDE.md')!.closest('.react-flow__node')!, { clientX: 10, clientY: 10 })
    const tip = await screen.findByRole('tooltip')
    expect(tip.textContent).toContain('lib/CLAUDE.md')
    expect(container.contains(tip)).toBe(false)
    expect(tip.parentElement).toBe(document.body)
  })
})

describe('ReferenceGraphSlot — referenceGraph.show (fake show channel)', () => {
  const instanceOf = (call = 0) => (channel.register.mock.calls[call] as unknown as [string, string])[1]
  const notify = async () => act(async () => channel.state.requests.get('slot-1')!())

  it('registers its slot with a fresh instance and unregisters the same instance on unmount', async () => {
    graphOnce(sampleReply())
    const { unmount } = render(<ReferenceGraphSlot slotId="slot-1" />)
    await waitFor(() => expect(channel.register).toHaveBeenCalledTimes(1))
    const [slot, instance] = channel.register.mock.calls[0] as unknown as [string, string]
    expect(slot).toBe('slot-1')
    expect(instance).toMatch(/^[0-9a-f-]{36}$/)
    await waitFor(() => expect(channel.take).toHaveBeenCalledWith('slot-1', instance))
    unmount()
    expect(channel.unregister).toHaveBeenCalledWith('slot-1', instance)
    render(<ReferenceGraphSlot slotId="slot-1" />)
    await waitFor(() => expect(channel.register).toHaveBeenCalledTimes(2))
    expect(instanceOf(1)).not.toBe(instance)
  })

  it('a request queued while it mounts is taken once registered and applied once the first graph arrives', async () => {
    let answer: (reply: LibraryReferenceGraphOk) => void = () => {}
    fake.busCommand.mockImplementation(
      (name: string) =>
        new Promise(resolve => {
          if (name === 'library.referenceGraph') answer = resolve
        }),
    )
    channel.state.queued.push({ target: { node: 'lib/p1.preset.yaml', mode: 'select' }, search: null, fit: false })
    render(<ReferenceGraphSlot slotId="slot-1" />)
    await waitFor(() => expect(channel.state.queued).toHaveLength(0))
    await act(async () => answer(sampleReply()))
    await waitFor(() => expect(nodeEl('lib/p1.preset.yaml')?.dataset.selected).toBe('true'))
    expect(nodeEl('lib/hooks/h1')!.dataset.dimmed).toBe('true')
  })

  it('the first take waits for the listener as well as the registration', async () => {
    graphOnce(sampleReply())
    let listen: () => void = () => {}
    channel.state.listening = new Promise<void>(resolve => (listen = resolve))
    render(<ReferenceGraphSlot slotId="slot-1" />)
    await waitFor(() => expect(channel.register).toHaveBeenCalled())
    await act(async () => {})
    expect(channel.take).not.toHaveBeenCalled()
    await act(async () => listen())
    await waitFor(() => expect(channel.take).toHaveBeenCalledWith('slot-1', instanceOf()))
  })

  it("the shell's notice makes it take the request: focus enters focus mode on that node", async () => {
    graphOnce(sampleReply())
    render(<ReferenceGraphSlot slotId="slot-1" />)
    await waitFor(() => expect(nodeEl('lib/nested.preset.yaml')).not.toBeNull())
    await waitFor(() => expect(channel.take).toHaveBeenCalled())
    channel.state.queued.push({ target: { node: 'lib/nested.preset.yaml', mode: 'focus' }, search: null, fit: false })
    await notify()
    await waitFor(() => expect(document.querySelector('[data-focus-chip]')?.textContent).toContain('nested'))
  })

  it('select on a node the focus chain hides leaves focus mode and selects it', async () => {
    graphOnce(sampleReply())
    render(<ReferenceGraphSlot slotId="slot-1" />)
    await waitFor(() => expect(nodeEl('lib/hooks/h1')).not.toBeNull())
    await waitFor(() => expect(channel.take).toHaveBeenCalled())
    channel.state.queued.push({ target: { node: 'lib/hooks/h1', mode: 'focus' }, search: null, fit: false })
    await notify()
    await waitFor(() => expect(document.querySelector('[data-focus-chip]')).not.toBeNull())
    channel.state.queued.push({ target: { node: 'lib/CLAUDE.md', mode: 'select' }, search: null, fit: false })
    await notify()
    await waitFor(() => expect(nodeEl('lib/CLAUDE.md')?.dataset.selected).toBe('true'))
    expect(document.querySelector('[data-focus-chip]')).toBeNull()
  })

  it('an unused item hidden by the Unused toggle turns the toggle back on', async () => {
    graphOnce(sampleReply())
    render(<ReferenceGraphSlot slotId="slot-1" />)
    await waitFor(() => expect(nodeEl('lib/old.md')).not.toBeNull())
    fireEvent.click(document.querySelector('[data-unused-toggle]')!)
    await waitFor(() => expect(document.querySelector('[data-unused-toggle]')!.getAttribute('aria-pressed')).toBe('false'))
    channel.state.queued.push({ target: { node: 'lib/old.md', mode: 'select' }, search: null, fit: false })
    await notify()
    await waitFor(() => expect(nodeEl('lib/old.md')?.dataset.selected).toBe('true'))
    expect(document.querySelector('[data-unused-toggle]')!.getAttribute('aria-pressed')).toBe('true')
  })

  it("a request for a node the graph does not have yet waits for the next graph; dropped if that one lacks it too", async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    graphOnce(sampleReply())
    render(<ReferenceGraphSlot slotId="slot-1" />)
    await waitFor(() => expect(nodeEl('lib/p1.preset.yaml')).not.toBeNull())
    await waitFor(() => expect(channel.take).toHaveBeenCalled())
    channel.state.queued.push({ target: { node: 'lib/new.md', mode: 'select' }, search: null, fit: false })
    await notify()
    const withNew = sampleReply()
    withNew.nodes.push(node('lib/new.md', 'Instruction'))
    withNew.edges.push({ from: 'lib/p1.preset.yaml', to: 'lib/new.md', via: 'item' })
    graphOnce(withNew)
    await act(async () => fake.emitLibraryChanged())
    await waitFor(() => expect(nodeEl('lib/new.md')?.dataset.selected).toBe('true'))
    expect(warn).not.toHaveBeenCalled()

    // Missing again after the next graph: dropped, and a later graph that has it does not revive it.
    channel.state.queued.push({ target: { node: 'lib/later.md', mode: 'select' }, search: null, fit: false })
    await notify()
    const stillWithout = sampleReply()
    stillWithout.nodes.push(node('lib/other.md', 'Instruction'))
    graphOnce(stillWithout)
    await act(async () => fake.emitLibraryChanged())
    await waitFor(() => expect(warn).toHaveBeenCalledWith(expect.stringContaining('dropped')))
    const withLater = sampleReply()
    withLater.nodes.push(node('lib/later.md', 'Instruction'))
    graphOnce(withLater)
    await act(async () => fake.emitLibraryChanged())
    await waitFor(() => expect(nodeEl('lib/later.md')).not.toBeNull())
    expect(nodeEl('lib/later.md')!.dataset.selected).toBe('false')
  })

  it('a search request fills the search box', async () => {
    graphOnce(sampleReply())
    render(<ReferenceGraphSlot slotId="slot-1" />)
    await waitFor(() => expect(nodeEl('lib/p1.preset.yaml')).not.toBeNull())
    await waitFor(() => expect(channel.take).toHaveBeenCalled())
    channel.state.queued.push({ target: null, search: 'nested', fit: true })
    await notify()
    await waitFor(() => expect((screen.getByRole('searchbox') as HTMLInputElement).value).toBe('nested'))
  })

  it('reports a touch on every pointer-down inside it, with its instance and the time', async () => {
    graphOnce(sampleReply())
    render(<ReferenceGraphSlot slotId="slot-1" />)
    await waitFor(() => expect(channel.register).toHaveBeenCalled())
    const root = document.querySelector('[data-reference-graph-slot]')!
    fireEvent.pointerDown(root)
    fireEvent.pointerDown(screen.getByRole('searchbox'))
    expect(channel.touch).toHaveBeenCalledTimes(2)
    expect(channel.touch).toHaveBeenCalledWith('slot-1', instanceOf(), expect.any(Number))
  })
})

// ADR-0594: a tab dragged to another window or into a slot mounts the viewer anew; what it showed comes along through the shell.
describe('ReferenceGraphSlot — a graph that is moved', () => {
  const P1 = 'lib/p1.preset.yaml'
  const pressed = (selector: string) => document.querySelector(selector)!.getAttribute('aria-pressed')
  const searchBox = () => screen.getByRole<HTMLInputElement>('searchbox')
  const chip = () => document.querySelector('[data-focus-chip]')
  const mounted = async () => {
    const view = render(<ReferenceGraphSlot slotId="slot-1" />)
    await waitFor(() => expect(nodeEl(P1)).not.toBeNull())
    await waitFor(() => expect(channel.take).toHaveBeenCalledWith('slot-1', channel.register.mock.lastCall![1]))
    return view
  }
  const select = (id: string) => fireEvent.click(nodeEl(id)!)
  const reported = async (part: object) =>
    waitFor(() => expect(JSON.parse(channel.state.kept.get('slot-1') ?? '{}')).toMatchObject(part))

  it('the next viewer has the selection, the focus chain, the search, the hidden kinds and Unused of the one before', async () => {
    graphOnce(sampleReply())
    const first = await mounted()
    fireEvent.click(document.querySelector('[data-kind-toggle="Hook"]')!)
    fireEvent.click(document.querySelector('[data-unused-toggle]')!)
    fireEvent.change(searchBox(), { target: { value: 'nested' } })
    fireEvent.doubleClick(nodeEl(P1)!)
    await waitFor(() => expect(chip()).not.toBeNull())
    await reported({ focus: P1, selected: P1, query: 'nested', showUnused: false, dimmedKinds: ['Hook'] })
    // As the shell does for a report from the window the tab left: what comes at the unmount counts for nothing.
    channel.state.registered.clear()
    first.unmount()

    await mounted()
    await waitFor(() => expect(chip()?.textContent).toContain('p1'))
    expect(nodeEl(P1)!.dataset.selected).toBe('true')
    expect(searchBox().value).toBe('nested')
    expect(pressed('[data-kind-toggle="Hook"]')).toBe('false')
    expect(pressed('[data-kind-toggle="Skill"]')).toBe('true')
    expect(pressed('[data-unused-toggle]')).toBe('false')
  })

  it('what changed right before the viewer goes is reported on its way out', async () => {
    graphOnce(sampleReply())
    const { unmount } = await mounted()
    fireEvent.change(searchBox(), { target: { value: 'last' } })
    unmount()
    expect(JSON.parse(channel.state.kept.get('slot-1')!)).toMatchObject({ query: 'last' })
  })

  it('a view that arrives after the first graph is taken too, and one whose nodes are gone keeps the rest', async () => {
    channel.state.kept.set('slot-1', JSON.stringify({ selected: 'lib/gone.md', focus: 'lib/gone.md', query: 'p', showUnused: true, dimmedKinds: [] }))
    let register: () => void = () => {}
    channel.register.mockImplementationOnce(async (slot: string, instance: string) => {
      await new Promise<void>(resolve => (register = resolve))
      channel.state.registered.add(`${slot}:${instance}`)
      return channel.state.kept.get(slot) ?? null
    })
    graphOnce(sampleReply())
    render(<ReferenceGraphSlot slotId="slot-1" />)
    await waitFor(() => expect(nodeEl(P1)).not.toBeNull())
    expect(searchBox().value).toBe('')
    await act(async () => register())
    expect(searchBox().value).toBe('p')
    expect(chip()).toBeNull()
    await reported({ selected: null, focus: null, query: 'p' })
  })

  it('a view changed before the shell answered is not overwritten, and is reported then', async () => {
    channel.state.kept.set('slot-1', JSON.stringify({ selected: null, focus: null, query: 'old', showUnused: true, dimmedKinds: [] }))
    let register: () => void = () => {}
    channel.register.mockImplementationOnce(async (slot: string, instance: string) => {
      await new Promise<void>(resolve => (register = resolve))
      channel.state.registered.add(`${slot}:${instance}`)
      return 'unused'
    })
    graphOnce(sampleReply())
    render(<ReferenceGraphSlot slotId="slot-1" />)
    fireEvent.change(searchBox(), { target: { value: 'typed' } })
    await waitFor(() => expect(channel.report).toHaveBeenCalled())
    await act(async () => register())
    expect(searchBox().value).toBe('typed')
    await reported({ query: 'typed' })
  })

  it('a request taken while the data loads goes on to the next viewer, and wins there over the kept view for its node', async () => {
    graphOnce(sampleReply())
    const first = await mounted()
    fireEvent.click(document.querySelector('[data-kind-toggle="Hook"]')!)
    select(P1)
    await reported({ selected: P1, dimmedKinds: ['Hook'] })
    first.unmount()

    fake.busCommand.mockImplementation(() => new Promise(() => {}))
    channel.state.queued.push({ target: { node: 'lib/CLAUDE.md', mode: 'select' }, search: null, fit: false })
    const loading = render(<ReferenceGraphSlot slotId="slot-1" />)
    await waitFor(() => expect(channel.state.pending?.takenBy).toBe(channel.register.mock.lastCall![1]))
    await act(async () => {})
    loading.unmount()
    expect(channel.state.pending).not.toBeNull()

    graphOnce(sampleReply())
    const third = await mounted()
    await waitFor(() => expect(nodeEl('lib/CLAUDE.md')?.dataset.selected).toBe('true'))
    expect(nodeEl(P1)!.dataset.selected).toBe('false')
    expect(pressed('[data-kind-toggle="Hook"]')).toBe('false')
    await waitFor(() => expect(channel.state.pending).toBeNull())

    // Applied once: what is selected after it stays selected in the viewer after that.
    select(P1)
    await reported({ selected: P1 })
    third.unmount()
    await mounted()
    await waitFor(() => expect(nodeEl(P1)?.dataset.selected).toBe('true'))
  })

  it('a request that changes nothing in the view, or is dropped, is reported as done all the same', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    graphOnce(sampleReply())
    await mounted()
    channel.state.queued.push({ target: null, search: null, fit: true })
    await act(async () => channel.state.requests.get('slot-1')!())
    await waitFor(() => expect(channel.report).toHaveBeenLastCalledWith('slot-1', expect.any(String), expect.any(String), channel.state.requests_made))
    expect(channel.state.pending).toBeNull()

    channel.state.queued.push({ target: { node: 'lib/never.md', mode: 'select' }, search: null, fit: false })
    await act(async () => channel.state.requests.get('slot-1')!())
    const without = sampleReply()
    without.nodes.push(node('lib/other.md', 'Instruction'))
    graphOnce(without)
    await act(async () => fake.emitLibraryChanged())
    await waitFor(() => expect(channel.state.pending).toBeNull())
  })
})

// ADR-0505: a key on a focused node resolves through the keymap's `referenceGraph` rows.
describe('ReferenceGraphSlot — node keys through the keymap', () => {
  const wrapper = (id: string) => nodeEl(id)!.closest('.react-flow__node') as HTMLElement
  const focusChip = () => document.querySelector('[data-focus-chip]')

  async function renderGraph() {
    graphOnce(sampleReply())
    render(<ReferenceGraphSlot slotId="slot-1" />)
    await waitFor(() => expect(nodeEl('lib/p1.preset.yaml')).not.toBeNull())
  }

  it.each([
    ['enter', { key: 'Enter' }],
    ['ctrl+enter', { key: 'Enter', ctrlKey: true }],
  ])('%s selects the node, as a click, and is consumed', async (_key, init) => {
    await renderGraph()
    expect(fireEvent.keyDown(wrapper('lib/p1.preset.yaml'), init)).toBe(false)
    await waitFor(() => expect(nodeEl('lib/p1.preset.yaml')!.dataset.selected).toBe('true'))
    expect(nodeEl('lib/hooks/h1')!.dataset.dimmed).toBe('true')
    expect(focusChip()).toBeNull()
  })

  it.each([
    ['shift+enter', { key: 'Enter', shiftKey: true }],
    ['space', { key: ' ' }],
    ['shift+space', { key: ' ', shiftKey: true }],
    ['ctrl+space', { key: ' ', ctrlKey: true }],
  ])('%s enters focus mode on the node, as a double-click, and is consumed', async (_key, init) => {
    await renderGraph()
    expect(fireEvent.keyDown(wrapper('lib/nested.preset.yaml'), init)).toBe(false)
    await waitFor(() => expect(focusChip()?.textContent).toContain('nested'))
  })

  it.each([
    ['alt+enter', { key: 'Enter', altKey: true }],
    ['meta+enter', { key: 'Enter', metaKey: true }],
    ['alt+shift+enter', { key: 'Enter', altKey: true, shiftKey: true }],
    ['alt+space', { key: ' ', altKey: true }],
    ['ctrl+alt+space', { key: ' ', ctrlKey: true, altKey: true }],
  ])('%s, a combination outside the default rows, neither selects nor focuses', async (_key, init) => {
    await renderGraph()
    expect(fireEvent.keyDown(wrapper('lib/p1.preset.yaml'), init)).toBe(true)
    await act(async () => {})
    expect(nodeEl('lib/p1.preset.yaml')!.dataset.selected).toBe('false')
    expect(focusChip()).toBeNull()
  })

  it('a composing Enter or Space (IME) is not taken; a plain Enter then selects', async () => {
    await renderGraph()
    expect(fireEvent.keyDown(wrapper('lib/p1.preset.yaml'), { key: 'Enter', isComposing: true })).toBe(true)
    expect(fireEvent.keyDown(wrapper('lib/p1.preset.yaml'), { key: ' ', isComposing: true })).toBe(true)
    await act(async () => {})
    expect(nodeEl('lib/p1.preset.yaml')!.dataset.selected).toBe('false')
    expect(focusChip()).toBeNull()
    expect(fireEvent.keyDown(wrapper('lib/p1.preset.yaml'), { key: 'Enter' })).toBe(false)
    await waitFor(() => expect(nodeEl('lib/p1.preset.yaml')!.dataset.selected).toBe('true'))
  })

  it('a key off a node (the focus chip) finds no node handler: Enter is not taken and the focus stays', async () => {
    await renderGraph()
    fireEvent.keyDown(wrapper('lib/nested.preset.yaml'), { key: ' ' })
    await waitFor(() => expect(focusChip()).not.toBeNull())
    for (const init of [{ key: 'Enter' }, { key: ' ' }, { key: 'Enter', shiftKey: true }]) {
      expect(fireEvent.keyDown(focusChip()!, init), init.key).toBe(true)
    }
    await act(async () => {})
    expect(focusChip()?.textContent).toContain('nested')
  })

  it('Enter or Space on a node the latest graph dropped, while React Flow still shows it, neither selects nor focuses', async () => {
    await renderGraph()
    const reloaded = sampleReply()
    reloaded.nodes = reloaded.nodes.filter(n => n.id !== 'lib/old.md')
    graphOnce(reloaded)
    await act(async () => fake.emitLibraryChanged())
    await waitFor(() => expect(nodeEl('lib/old.md')).toBeNull())
    fireEvent.keyDown(wrapper('lib/nested.preset.yaml'), { key: ' ' })
    await waitFor(() => expect(focusChip()?.textContent).toContain('nested'))
    // jsdom cannot hold React Flow's unmount back, so the old wrapper is stood in by hand, where React Flow keeps its nodes.
    const stale = document.createElement('div')
    stale.className = 'react-flow__node'
    stale.dataset.id = 'lib/old.md'
    stale.tabIndex = 0
    document.querySelector('.react-flow__nodes')!.appendChild(stale)
    fireEvent.keyDown(stale, { key: 'Enter' })
    await act(async () => {})
    expect(nodeEl('lib/nested.preset.yaml')!.dataset.selected).toBe('true')
    fireEvent.keyDown(stale, { key: ' ' })
    await act(async () => {})
    expect(focusChip()?.textContent).toContain('nested')
    stale.remove()
  })

  it('a key the user took off the nodes does nothing: the viewer answers none itself where the keymap runs', async () => {
    userRows = { rev: 1, file: 'ok', bindings: [{ key: 'enter', area: 'referenceGraph', command: null }] }
    await renderGraph()
    fireEvent.keyDown(wrapper('lib/p1.preset.yaml'), { key: 'Enter' })
    await act(async () => {})
    expect(nodeEl('lib/p1.preset.yaml')!.dataset.selected).toBe('false')
  })

  it('a user row rebinds: f on a node runs referenceGraph.focusNode', async () => {
    userRows = { rev: 1, file: 'ok', bindings: [{ key: 'f', area: 'referenceGraph', command: 'referenceGraph.focusNode' }] }
    await renderGraph()
    expect(fireEvent.keyDown(wrapper('lib/nested.preset.yaml'), { key: 'f', code: 'KeyF' })).toBe(false)
    await waitFor(() => expect(focusChip()?.textContent).toContain('nested'))
  })
})

describe('ReferenceGraphSlot — a node\'s "Go to location" (OD6 · Q8)', () => {
  const wrapper = (id: string) => nodeEl(id)!.closest('.react-flow__node') as HTMLElement
  const menuItems = () =>
    [...document.querySelectorAll('[data-graph-node-menu-item]')].map(el => el.getAttribute('data-graph-node-menu-item'))
  const goTo = () => document.querySelector<HTMLElement>('[data-graph-node-menu-item="go-to-location"]')

  function inSlot() {
    const slotMenu = vi.fn()
    render(
      // Inside a slot which, like `LayoutLeaf`, has its own context menu.
      <div onContextMenu={slotMenu}>
        <ReferenceGraphSlot slotId="slot-1" />
      </div>,
    )
    return slotMenu
  }

  it("a library node's menu holds only Go to location, which reveals its path in the library (no number)", async () => {
    const reply = sampleReply()
    graphOnce(reply)
    const slotMenu = inSlot()
    await waitFor(() => expect(nodeEl('lib/skills/s1')).not.toBeNull())
    fireEvent.contextMenu(wrapper('lib/skills/s1'))
    expect(menuItems()).toEqual(['go-to-location'])
    expect(goTo()!.textContent).toBe('Go to location')
    expect(slotMenu).not.toHaveBeenCalled()
    // The real path: the menu takes the focus, a row holds it, and choosing the row closes the menu from inside it.
    await waitFor(() => expect(document.activeElement?.getAttribute('role')).toBe('menu'))
    fireEvent.keyDown(document.activeElement!, { key: 'ArrowDown' })
    expect(document.activeElement).toBe(goTo())
    fireEvent.keyDown(document.activeElement!, { key: 'Enter' })
    await waitFor(() => expect(screenCmd.run).toHaveBeenCalledWith('libraryView.reveal', { path: 'lib/skills/s1' }))
    expect(menuItems()).toEqual([])
    // The menu's cleanup put the focus back on the node it came from — not <body>.
    expect(document.activeElement).toBe(wrapper('lib/skills/s1'))
  })

  // A right-click that sends no press first (a pen, a script): the node taking the focus closes the open menu in the same handler.
  it("a second node's menu opened over the first one closes on Esc, with the focus back on the second node", async () => {
    graphOnce(sampleReply())
    inSlot()
    await waitFor(() => expect(nodeEl('lib/CLAUDE.md')).not.toBeNull())
    fireEvent.contextMenu(wrapper('lib/CLAUDE.md'))
    await waitFor(() => expect(document.activeElement?.getAttribute('role')).toBe('menu'))
    fireEvent.contextMenu(wrapper('lib/settings.json'))
    expect(menuItems()).toEqual(['go-to-location'])
    expect(document.activeElement?.getAttribute('role')).toBe('menu')
    fireEvent.keyDown(document.activeElement!, { key: 'Escape' })
    expect(menuItems()).toEqual([])
    expect(document.activeElement).toBe(wrapper('lib/settings.json'))
  })

  it('a graph update that removed the node while its menu was open: closing hands the focus to the canvas, not <body>', async () => {
    graphOnce(sampleReply())
    inSlot()
    await waitFor(() => expect(nodeEl('lib/settings.json')).not.toBeNull())
    fireEvent.contextMenu(wrapper('lib/settings.json'))
    await waitFor(() => expect(document.activeElement?.getAttribute('role')).toBe('menu'))
    const next = sampleReply()
    next.nodes = next.nodes.filter(n => n.id !== 'lib/settings.json')
    next.edges = next.edges.filter(e => e.to !== 'lib/settings.json')
    graphOnce(next)
    await act(async () => fake.emitLibraryChanged())
    await waitFor(() => expect(nodeEl('lib/settings.json')).toBeNull())
    fireEvent.keyDown(document.activeElement!, { key: 'Escape' })
    expect(menuItems()).toEqual([])
    expect(document.activeElement).toBe(document.querySelector('.rg-canvas'))
  })

  it("an agent node shows its open preset window or slot; with none (and no tree-row command) the note line says so", async () => {
    graphOnce(sampleReply())
    inSlot()
    await waitFor(() => expect(nodeEl('agent:alpha')).not.toBeNull())
    fireEvent.contextMenu(wrapper('agent:alpha'))
    fireEvent.click(goTo()!)
    await waitFor(() => expect(screenCmd.agentPlace).toHaveBeenCalledWith('alpha'))
    expect((await screen.findByRole('status')).textContent).toContain('No open place found for this agent.')
    expect(screenCmd.run).not.toHaveBeenCalled()
    fireEvent.click(screen.getByRole('button', { name: 'Dismiss' }))
    expect(screen.queryByRole('status')).toBeNull()

    screenCmd.agentPlace.mockResolvedValue('window')
    fireEvent.contextMenu(wrapper('agent:beta'))
    fireEvent.click(goTo()!)
    await waitFor(() => expect(screenCmd.agentPlace).toHaveBeenCalledWith('beta'))
    expect(screen.queryByRole('status')).toBeNull()
  })

  it('a refused reveal is worded in the note line', async () => {
    graphOnce(sampleReply())
    screenCmd.run.mockRejectedValue(new Error('no UI is open'))
    inSlot()
    await waitFor(() => expect(nodeEl('lib/CLAUDE.md')).not.toBeNull())
    fireEvent.contextMenu(wrapper('lib/CLAUDE.md'))
    fireEvent.click(goTo()!)
    expect((await screen.findByRole('status')).textContent).toContain('CLAUDE.md could not be shown in the library: no UI is open')
  })

  it("a Missing or Unknown node has no menu — the right-click goes on to the slot's own", async () => {
    const reply = sampleReply()
    reply.nodes.push(node('lib/gone.md', 'Missing'))
    reply.nodes.push(node('lib/p2.preset.yaml#skill:0:x', 'Unknown', { name: 'x' }))
    reply.edges.push({ from: 'lib/p2.preset.yaml', to: 'lib/gone.md', via: 'item' })
    reply.edges.push({ from: 'lib/p2.preset.yaml', to: 'lib/p2.preset.yaml#skill:0:x', via: 'item' })
    graphOnce(reply)
    const slotMenu = inSlot()
    await waitFor(() => expect(nodeEl('lib/gone.md')).not.toBeNull())
    fireEvent.contextMenu(wrapper('lib/gone.md'))
    fireEvent.contextMenu(wrapper('lib/p2.preset.yaml#skill:0:x'))
    expect(menuItems()).toEqual([])
    expect(slotMenu).toHaveBeenCalledTimes(2)
  })

  it('the Menu key or Shift+F10 on a focused node opens the same menu; Esc closes it and the focus goes back to the node', async () => {
    expect(isMenuKey('ContextMenu', false)).toBe(true)
    expect(isMenuKey('F10', true)).toBe(true)
    expect(isMenuKey('F10', false)).toBe(false)
    graphOnce(sampleReply())
    inSlot()
    await waitFor(() => expect(nodeEl('lib/CLAUDE.md')).not.toBeNull())
    const el = wrapper('lib/CLAUDE.md')
    el.focus()
    fireEvent.keyDown(el, { key: 'F10', shiftKey: true })
    expect(menuItems()).toEqual(['go-to-location'])
    await waitFor(() => expect(document.activeElement?.getAttribute('role')).toBe('menu'))
    fireEvent.keyDown(document.activeElement!, { key: 'Escape' })
    expect(menuItems()).toEqual([])
    expect(document.activeElement).toBe(el)
    fireEvent.keyDown(el, { key: 'ContextMenu' })
    expect(menuItems()).toEqual(['go-to-location'])
  })

  it('the Menu key on a node with no room below opens its menu above the node, clear of it, at its left edge', async () => {
    graphOnce(sampleReply())
    inSlot()
    await waitFor(() => expect(nodeEl('lib/CLAUDE.md')).not.toBeNull())
    const el = wrapper('lib/CLAUDE.md')
    el.focus()
    const bottom = window.innerHeight
    vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
      if (this.getAttribute('role') === 'menu') return new DOMRect(0, 0, 150, 100)
      return this === el ? new DOMRect(60, bottom - 40, 120, 30) : new DOMRect(0, 0, 800, bottom)
    })
    fireEvent.keyDown(el, { key: 'ContextMenu' })
    const box = document.querySelector<HTMLElement>('[role="menu"]')!
    expect(parseFloat(box.style.top) + 100).toBeLessThanOrEqual(bottom - 40)
    expect(box.style.left).toBe('60px')
  })
})

// Reads the stylesheet source with Node fs — the reason and declaration shape are the same as `store/chatStyleStore.test.ts` (a CSS
//   `?raw` import is stubbed to '' outside index.css by vitest.config.ts). jsdom lays nothing out, so wrapping is checked in the source.
declare function require(id: string): { readFileSync(p: string, enc: string): string }
declare const process: { cwd(): string }

describe('ReferenceGraphSlot — toolbar stylesheet', () => {
  it('the toolbar is set to wrap, not to scroll sideways', () => {
    const css = require('node:fs').readFileSync(`${process.cwd()}/src/slots/reference-graph/referenceGraph.css`, 'utf8')
    const block = css.match(/\.rg-toolbar\s*\{([^}]*)\}/)?.[1] ?? ''
    expect(block).toMatch(/flex-wrap:\s*wrap/)
    expect(block).not.toMatch(/overflow(-x)?:/)
  })
})

// T-281: React Flow's window-wide key listeners (`useKeyPress`) act on keys typed in any input while a modifier is held.
describe('ReferenceGraphSlot — keys typed elsewhere in the window', () => {
  it.each([
    ['Shift', 'ShiftLeft', { shiftKey: true }],
    ['Control', 'ControlLeft', { ctrlKey: true }],
  ])('%s held and Space typed twice in an input outside the graph is left to the input', async (key, code, held) => {
    graphOnce(sampleReply())
    render(
      <>
        <input data-testid="outside" />
        <ReferenceGraphSlot slotId="slot-1" />
      </>,
    )
    await waitFor(() => expect(nodeEl('lib/p1.preset.yaml')).not.toBeNull())
    const input = screen.getByTestId('outside')
    const space = { key: ' ', code: 'Space', ...held }
    expect(fireEvent.keyDown(input, { key, code, ...held }), 'the modifier').toBe(true)
    for (const nth of ['first', 'second']) {
      expect(fireEvent.keyDown(input, space), nth).toBe(true)
      fireEvent.keyUp(input, space)
    }
  })
})

// ADR-0609. With `fakeCanvas` a name needs 7.5 px for each character and 28.1 px around it.
describe('ReferenceGraphSlot — the widths of the columns', () => {
  beforeEach(useEndFrames)

  const wrapper = (id: string) => nodeEl(id)!.closest('.react-flow__node') as HTMLElement
  const widthOf = (id: string) => parseFloat(wrapper(id).style.width)
  const xOf = (id: string) => parseFloat(/translate\(([-\d.]+)px/.exec(wrapper(id).style.transform)![1])
  const renamed = (id: string, name: string) => {
    const reply = sampleReply()
    reply.nodes = reply.nodes.map(n => (n.id === id ? { ...n, name } : n))
    return reply
  }
  const show = async (reply: LibraryReferenceGraphOk) => {
    graphOnce(reply)
    render(<ReferenceGraphSlot slotId="slot-1" />)
    await waitFor(() => expect(nodeEl('lib/p1.preset.yaml')).not.toBeNull())
  }
  const update = async (reply: LibraryReferenceGraphOk) => {
    graphOnce(reply)
    await act(async () => fake.emitLibraryChanged())
  }

  it('draws every node of a column as wide as the widest text in it', async () => {
    await show(renamed('lib/p2.preset.yaml', 'x'.repeat(20)))
    expect([widthOf('lib/p1.preset.yaml'), widthOf('lib/p2.preset.yaml')]).toEqual([179, 179])
    expect([widthOf('agent:alpha'), widthOf('agent:beta')]).toEqual([96, 96])
    expect(xOf('lib/nested.preset.yaml') - xOf('lib/p1.preset.yaml')).toBeCloseTo(179 + 80)
  })

  it('a hidden node still counts: the Unused toggle moves and resizes nothing', async () => {
    const reply = sampleReply()
    reply.nodes.push(node('lib/u.preset.yaml', 'Preset', { name: 'u'.repeat(20), used: null }))
    reply.edges.push({ from: 'agent:alpha', to: 'lib/u.preset.yaml', via: 'attach' })
    await show(reply)
    expect(widthOf('lib/p1.preset.yaml')).toBe(179)
    const before = [wrapper('lib/p1.preset.yaml').style.width, wrapper('lib/skills/s1').style.transform]
    fireEvent.click(document.querySelector('[data-unused-toggle]')!)
    await waitFor(() => expect(nodeEl('lib/u.preset.yaml')).toBeNull())
    expect([wrapper('lib/p1.preset.yaml').style.width, wrapper('lib/skills/s1').style.transform]).toEqual(before)
    // An update that lays the graph out while the node is hidden.
    await update({ ...reply, nodes: reply.nodes.map(n => (n.id === 'agent:beta' ? { ...n, name: 'b'.repeat(20) } : n)) })
    await waitFor(() => expect(widthOf('agent:alpha')).toBe(179))
    expect(nodeEl('lib/u.preset.yaml')).toBeNull()
    expect(widthOf('lib/p1.preset.yaml')).toBe(179)
  })

  it('a mount that can no longer be read widens the columns of its nodes', async () => {
    await show(sampleReply())
    expect(widthOf('lib/p1.preset.yaml')).toBe(96)
    const reply = sampleReply()
    const problem = { code: 'library-unavailable', args: {} }
    reply.nodes = reply.nodes.map(n => (n.id === 'lib/p2.preset.yaml' ? { ...n, problem } : n))
    reply.unavailable = [{ mount: 'lib', state: 'missing', why: 'gone' }]
    await update(reply)
    // PRESET with its letter-spacing, the gap, Mount missing, and what is around them.
    await waitFor(() => expect(widthOf('lib/p1.preset.yaml')).toBe(Math.ceil(6 * 6.6 + 6 + 13 * 6 + 28.1)))
    expect(nodeEl('lib/p2.preset.yaml')!.textContent).toContain('Mount missing')
  })

  it('a node that got a longer name widens its column, and the columns right of it move; a name that fits moves nothing', async () => {
    await show(sampleReply())
    expect(widthOf('lib/p1.preset.yaml')).toBe(96)
    const x = xOf('lib/nested.preset.yaml')
    await update(renamed('lib/p2.preset.yaml', 'x'.repeat(20)))
    await waitFor(() => expect(widthOf('lib/p1.preset.yaml')).toBe(179))
    expect(xOf('lib/nested.preset.yaml')).toBeCloseTo(x + 179 - 96)
    expect(nodeEl('lib/p2.preset.yaml')!.querySelector('[data-flash]')).not.toBeNull()

    frames.mockClear()
    const fits = renamed('lib/p2.preset.yaml', 'x'.repeat(20))
    await update({ ...fits, nodes: fits.nodes.map(n => (n.id === 'lib/p1.preset.yaml' ? { ...n, name: 'p1b' } : n)) })
    await waitFor(() => expect(nodeEl('lib/p1.preset.yaml')!.textContent).toContain('p1b'))
    expect(frames).not.toHaveBeenCalled()
    expect(widthOf('lib/p1.preset.yaml')).toBe(179)
  })

  it('a switch of the language lays the graph out with the widths of its words, and a fitted view fits again', async () => {
    vi.spyOn(Element.prototype, 'getBoundingClientRect').mockReturnValue(new DOMRect(0, 0, 800, 600))
    // A short name for `settings.json`, so the word INSTRUCTIONS is the widest text of its column.
    await show(renamed('lib/settings.json', 'cfg'))
    const view = () => document.querySelector<HTMLElement>('.react-flow__viewport')!.style.transform
    // INSTRUCTIONS: 12 letters of 6 px and 0.6 px of spacing. The Korean word is under the lower limit.
    expect(widthOf('lib/CLAUDE.md')).toBe(108)
    const before = view()
    fireEvent.click(nodeEl('lib/p1.preset.yaml')!)
    try {
      act(() => setLanguage('ko'))
      await waitFor(() => expect(widthOf('lib/CLAUDE.md')).toBe(96))
      expect(nodeEl('lib/CLAUDE.md')!.textContent).toContain(t('referenceGraph.kindInstruction'))
      await waitFor(() => expect(view()).not.toBe(before))
      expect(nodeEl('lib/p1.preset.yaml')!.dataset.selected).toBe('true')
    } finally {
      act(() => setLanguage('en'))
    }
    await waitFor(() => expect(widthOf('lib/CLAUDE.md')).toBe(108))
    await waitFor(() => expect(view()).toBe(before))
  })

  // T-407. The fake ResizeObserver never reports, so React Flow has measured no node here.
  it('the lines wait for no measuring of the nodes: they stand between the borders the layout gives, also after an update that widens a column', async () => {
    await show(sampleReply())
    /** How far each line starts right of its source and ends left of its target, and how far off the middle of their heights. */
    const ends = () =>
      [...document.querySelectorAll<SVGElement>('.react-flow__edge')].map(line => {
        const box = (id: string) => {
          const style = nodeEl(id)!.closest<HTMLElement>('.react-flow__node')!.style
          const [, x, y] = /translate\(([-\d.]+)px, ?([-\d.]+)px/.exec(style.transform)!.map(Number)
          return { x, y, width: parseFloat(style.width) }
        }
        const [from, to] = (JSON.parse(line.dataset.id!) as string[]).slice(0, 2).map(box)
        const at = line.querySelector('path')!.getAttribute('d')!.match(/-?[\d.]+/g)!.map(Number)
        return [at[0] - from.x - from.width, at[1] - from.y - 23, to.x - at[at.length - 2], at[at.length - 1] - to.y - 23].map(n => Number(n.toFixed(3)))
      })
    expect(ends()).toEqual(sampleReply().edges.map(() => [1.7, 0, 1.7, 0]))
    await update(renamed('lib/p2.preset.yaml', 'x'.repeat(20)))
    await waitFor(() => expect(widthOf('lib/p2.preset.yaml')).toBe(179))
    expect(ends()).toEqual(sampleReply().edges.map(() => [1.7, 0, 1.7, 0]))
  })

  it('without a canvas the graph is drawn all the same, its columns at the upper limit', async () => {
    vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(null)
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    await show(sampleReply())
    expect([widthOf('agent:alpha'), widthOf('lib/CLAUDE.md')]).toEqual([240, 240])
  })
})

// ADR-0609: nothing came or went, so the user keeps the view they have.
describe('ReferenceGraphSlot — the view when only the widths of the columns change', () => {
  interface View {
    x: number
    y: number
    zoom: number
  }
  const observers = new Set<{ cb: ResizeObserverCallback; seen: Set<Element> }>()
  let size = { width: 0, height: 0 }

  beforeEach(() => {
    useEndFrames()
    observers.clear()
    size = { width: 800, height: 600 }
    vi.stubGlobal(
      'ResizeObserver',
      class {
        own = { cb: (() => {}) as ResizeObserverCallback, seen: new Set<Element>() }
        constructor(cb: ResizeObserverCallback) {
          this.own.cb = cb
          observers.add(this.own)
        }
        observe(el: Element) {
          this.own.seen.add(el)
        }
        unobserve(el: Element) {
          this.own.seen.delete(el)
        }
        disconnect() {
          observers.delete(this.own)
        }
      },
    )
    vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(() => new DOMRect(0, 0, size.width, size.height))
  })

  /** The canvas gets this size; 0 = the slot is not drawn. What watches it (the slot, React Flow's zoom) hears of it, the nodes are left out. */
  const resize = (width: number, height: number) =>
    act(async () => {
      size = { width, height }
      for (const { cb, seen } of [...observers])
        for (const target of seen)
          if (!target.classList.contains('react-flow__node')) cb([{ target, contentRect: new DOMRect(0, 0, width, height) } as unknown as ResizeObserverEntry], {} as ResizeObserver)
    })
  const hide = () => resize(0, 0)
  const unhide = () => resize(800, 600)

  const canvas = () => document.querySelector<HTMLElement>('.react-flow__renderer')!
  /** The viewport as d3 holds it, which also shows a NaN that the style attribute would refuse. */
  const view = (): View => {
    const { x, y, k } = (canvas() as unknown as { __zoom: { x: number; y: number; k: number } }).__zoom
    return { x, y, zoom: k }
  }
  /** The nodes and the viewport have arrived: no frame is due, and d3 has dropped the transition it keeps on the element. */
  const settled = () =>
    waitFor(() => {
      expect(due.size).toBe(0)
      expect((canvas() as unknown as { __transition?: unknown }).__transition).toBeUndefined()
    })
  const wrapper = (id: string) => nodeEl(id)?.closest('.react-flow__node') as HTMLElement | undefined
  const placeOf = (id: string) => {
    const [, x, y] = /translate\(([-\d.]+)px, ?([-\d.]+)px/.exec(wrapper(id)!.style.transform)!
    return { x: Number(x), y: Number(y) }
  }
  /** Where a node stands on the screen in the view `v`. */
  const onScreen = (id: string, v = view()) => {
    const at = placeOf(id)
    return { x: at.x * v.zoom + v.x, y: at.y * v.zoom + v.y, zoom: v.zoom }
  }
  /** The drawn node nearest the middle of the canvas, and where it stands. Every node is 96 px wide then. */
  const nearMiddle = () => {
    const off = ({ x, y, zoom }: View) => Math.hypot(x + 48 * zoom - size.width / 2, y + 23 * zoom - size.height / 2)
    return sampleReply()
      .nodes.filter(({ id }) => nodeEl(id) !== null)
      .map(({ id }) => ({ id, at: onScreen(id) }))
      .reduce((best, n) => (off(n.at) < off(best.at) ? n : best))
  }
  const expectAt = (is: View, was: View) => {
    expect(is.x).toBeCloseTo(was.x, 3)
    expect(is.y).toBeCloseTo(was.y, 3)
    expect(is.zoom).toBeCloseTo(was.zoom, 6)
  }

  /** The user zooms with the wheel, and d3's own wait for the end of it passes. */
  const zoomByWheel = (clientX = 300, clientY = 200) => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
    try {
      const before = view()
      act(() => {
        fireEvent.wheel(document.querySelector('.react-flow__pane')!, { deltaY: -200, clientX, clientY })
        vi.advanceTimersByTime(500)
      })
      expect(view().zoom).not.toBe(before.zoom)
    } finally {
      vi.useRealTimers()
    }
  }
  const search = (query: string) => fireEvent.change(screen.getByRole('searchbox', { name: 'Search by name' }), { target: { value: query } })

  const open = async () => {
    graphOnce(sampleReply())
    render(<ReferenceGraphSlot slotId="slot-1" />)
    await waitFor(() => expect(nodeEl('lib/skills/s1')).not.toBeNull())
    await unhide()
    await settled()
  }
  const update = async (reply: LibraryReferenceGraphOk) => {
    graphOnce(reply)
    await act(async () => fake.emitLibraryChanged())
  }
  /** A longer name for p2: the column of the presets goes from 96 to 179 px, and what is right of it moves. */
  const widen = async () => {
    const x = placeOf('lib/nested.preset.yaml').x
    await update({ ...sampleReply(), nodes: sampleReply().nodes.map(n => (n.id === 'lib/p2.preset.yaml' ? { ...n, name: 'x'.repeat(20) } : n)) })
    await waitFor(() => expect(placeOf('lib/nested.preset.yaml').x).toBeCloseTo(x + 83))
    await settled()
  }
  const addNode = async () => {
    await update({ ...sampleReply(), nodes: [...sampleReply().nodes, node('agent:new', 'Agent')] })
    await waitFor(() => expect(nodeEl('agent:new')).not.toBeNull())
    await settled()
  }
  /** An update with a new node in the chain of `lib/<name>`. */
  const addNodeIn = async (name: string) => {
    await update({ ...sampleReply(), nodes: [...sampleReply().nodes, node('lib/user.preset.yaml', 'Preset')], edges: [...sampleReply().edges, edge('lib/user.preset.yaml', `lib/${name}`)] })
    await waitFor(() => expect(nodeEl('lib/user.preset.yaml')).not.toBeNull())
    await settled()
  }
  const dropNode = async (id: string) => {
    await update({ ...sampleReply(), nodes: sampleReply().nodes.filter(n => n.id !== id) })
    await waitFor(() => expect(nodeEl(id)).toBeNull())
  }
  /** Enough new nodes that the whole graph needs another fit. */
  const addColumnOfNodes = async () => {
    const more = Array.from({ length: 12 }, (_, i) => node(`agent:more${i}`, 'Agent'))
    await update({ ...sampleReply(), nodes: [...sampleReply().nodes, ...more] })
    await waitFor(() => expect(nodeEl('agent:more0')).not.toBeNull())
    await settled()
  }
  const ask = async (request: unknown) => {
    channel.state.queued.push(request)
    await act(async () => channel.state.requests.get('slot-1')!())
    await settled()
  }
  /** Fits what is drawn, as the button does; the view before equals the one after = it was that fit. */
  const pressFit = async () => {
    fireEvent.click(screen.getByRole('button', { name: 'Fit' }))
    await settled()
  }

  it.each(['drawn', 'hidden'])('the user zoomed: the selected node stays where it is on the screen (%s)', async how => {
    await open()
    fireEvent.click(nodeEl('lib/nested.preset.yaml')!)
    zoomByWheel()
    const was = onScreen('lib/nested.preset.yaml')
    if (how === 'hidden') await hide()
    await widen()
    if (how === 'hidden') await unhide()
    await settled()
    expectAt(onScreen('lib/nested.preset.yaml'), was)
  })

  it.each(['drawn', 'hidden'])('the user zoomed in focus mode: no fit to the chain (%s)', async how => {
    await open()
    fireEvent.doubleClick(nodeEl('lib/nested.preset.yaml')!)
    await waitFor(() => expect(nodeEl('lib/hooks/h1')).toBeNull())
    await settled()
    zoomByWheel()
    const was = onScreen('lib/nested.preset.yaml')
    if (how === 'hidden') await hide()
    await widen()
    if (how === 'hidden') await unhide()
    await settled()
    expectAt(onScreen('lib/nested.preset.yaml'), was)
  })

  it.each(['drawn', 'hidden'])('the user zoomed during a search: no fit to the matches, and clearing it goes back to the view before it (%s)', async how => {
    await open()
    zoomByWheel(790, 300)
    zoomByWheel(790, 300)
    const before = nearMiddle()
    search('nested')
    await settled()
    fireEvent.click(nodeEl('lib/nested.preset.yaml')!)
    zoomByWheel()
    const was = onScreen('lib/nested.preset.yaml')
    if (how === 'hidden') await hide()
    await widen()
    if (how === 'hidden') await unhide()
    await settled()
    expectAt(onScreen('lib/nested.preset.yaml'), was)

    search('')
    await settled()
    expectAt(onScreen(before.id), before.at)
  })

  it('a view that is still a fit is fitted again, to the same nodes: the whole graph, a chain, the whole graph during a search', async () => {
    await open()
    await widen()
    let was = view()
    await pressFit()
    expectAt(view(), was)

    await update(sampleReply())
    await settled()
    fireEvent.doubleClick(nodeEl('lib/nested.preset.yaml')!)
    await settled()
    await widen()
    was = view()
    await pressFit()
    expectAt(view(), was)
    fireEvent.click(document.querySelector('[data-focus-chip]')!)

    await update(sampleReply())
    search('nested')
    await settled()
    await pressFit()
    await widen()
    was = view()
    await pressFit()
    expectAt(view(), was)
  })

  it('hidden while still a fit: fitted when it is drawn again, at the size it gets then', async () => {
    await open()
    search('nested')
    await settled()
    await pressFit()
    await hide()
    await widen()
    await resize(500, 400)
    // At once, not by an animation.
    const was = view()
    await pressFit()
    expectAt(view(), was)
  })

  const pressFitAndLook = async () => {
    fireEvent.click(screen.getByRole('button', { name: 'Fit' }))
    const from = view()
    await waitFor(() => expect(view()).not.toEqual(from))
  }

  const FITS: Record<string, () => Promise<void>> = {
    Fit: async () => {
      search('nested')
      await settled()
      await pressFit()
    },
    'leaving focus mode': async () => {
      search('nested')
      await settled()
      fireEvent.doubleClick(nodeEl('lib/nested.preset.yaml')!)
      await settled()
      fireEvent.click(document.querySelector('[data-focus-chip]')!)
      await settled()
    },
    'a show request': () => ask({ target: null, search: 'nested', fit: true }),
  }
  describe.each(Object.keys(FITS))('the whole graph fitted during a search by %s', by => {
    it.each(['before', 'after'])('is not the view from before the search, which stays the user\'s: other widths %s the search is cleared', async when => {
      await open()
      zoomByWheel(790, 300)
      zoomByWheel(790, 300)
      const before = nearMiddle()
      await FITS[by]()
      if (when === 'before') await widen()
      search('')
      await settled()
      if (when === 'after') await widen()
      expectAt(onScreen(before.id), before.at)
    })

    // T-406
    it('is gone when the search is cleared: an update with another node keeps the view shown again', async () => {
      await open()
      zoomByWheel(790, 300)
      zoomByWheel(790, 300)
      const before = nearMiddle()
      await FITS[by]()
      search('')
      await settled()
      await addNode()
      expectAt(onScreen(before.id), before.at)
    })
  })

  // T-406
  it('a focus chain fitted, then left with ×: the whole graph is fitted, and an update with other nodes fits it anew', async () => {
    await open()
    fireEvent.doubleClick(nodeEl('lib/old.md')!)
    await settled()
    await pressFit()
    fireEvent.click(document.querySelector('[data-focus-chip]')!)
    await settled()
    await addColumnOfNodes()
    const was = view()
    await pressFit()
    expectAt(view(), was)
  })

  /** Focus mode on an unused node, its chain on the canvas. */
  const FOCUS_FITS: Record<string, () => Promise<void>> = {
    Fit: async () => {
      await open()
      fireEvent.doubleClick(nodeEl('lib/old.md')!)
      await settled()
      await pressFit()
    },
    'a viewer mounted anew': async () => {
      channel.state.kept.set('slot-1', JSON.stringify({ selected: null, focus: 'lib/old.md', query: '', showUnused: true, dimmedKinds: [] }))
      graphOnce(sampleReply())
      render(<ReferenceGraphSlot slotId="slot-1" />)
      await waitFor(() => expect(document.querySelector('[data-focus-chip]')).not.toBeNull())
      await waitFor(() => expect(nodeEl('lib/old.md')).not.toBeNull())
      await unhide()
      await settled()
    },
    'a show request': async () => {
      await open()
      await ask({ target: { node: 'lib/old.md', mode: 'focus' }, search: null, fit: true })
    },
  }
  it.each(['on the first graph', 'after it'])('a kept focus fits its chain: %s', async when => {
    let register: () => void = () => {}
    if (when === 'after it') {
      channel.register.mockImplementationOnce(async (slot: string, instance: string) => {
        await new Promise<void>(resolve => (register = resolve))
        channel.state.registered.add(`${slot}:${instance}`)
        return channel.state.kept.get(slot) ?? null
      })
    }
    const mounted = FOCUS_FITS['a viewer mounted anew']()
    if (when === 'after it') {
      await waitFor(() => expect(nodeEl('lib/skills/s1')).not.toBeNull())
      await act(async () => register())
    }
    await mounted
    const was = view()
    await pressFit()
    expectAt(view(), was)
  })

  /** Ends focus mode with the canvas still on the chain. */
  const FOCUS_ENDS: Record<string, () => Promise<void>> = {
    'a search begun in it is cleared after ×': async () => {
      search('old')
      await settled()
      fireEvent.click(document.querySelector('[data-focus-chip]')!)
      await settled()
      search('')
    },
    'Unused is switched off': async () => void fireEvent.click(document.querySelector('[data-unused-toggle]')!),
    'a request selects a node outside the chain': () => ask({ target: { node: 'lib/hooks/h1', mode: 'select' }, search: null, fit: false }),
  }
  // T-406
  describe.each(Object.keys(FOCUS_FITS))('a focus chain fitted by %s is not the whole graph fitted', by => {
    it.each(Object.keys(FOCUS_ENDS))('%s: an update with another node keeps the view', async end => {
      await FOCUS_FITS[by]()
      expect(document.querySelector('[data-focus-chip]')).not.toBeNull()
      await FOCUS_ENDS[end]()
      await waitFor(() => expect(document.querySelector('[data-focus-chip]')).toBeNull())
      await settled()
      const selected = nodeEl('lib/hooks/h1')!.dataset.selected === 'true'
      const before = selected ? { id: 'lib/hooks/h1', at: onScreen('lib/hooks/h1') } : nearMiddle()
      await addNode()
      expectAt(onScreen(before.id), before.at)
    })
  })

  it('the node in focus of a kept view is gone: the whole graph is fitted, and an update with other nodes fits it anew', async () => {
    channel.state.kept.set('slot-1', JSON.stringify({ selected: null, focus: 'lib/gone.md', query: '', showUnused: true, dimmedKinds: [] }))
    await open()
    await addColumnOfNodes()
    const was = view()
    await pressFit()
    expectAt(view(), was)
  })

  it.each(['that graph', 'the one of the next update'])('an update that leaves no node, in focus mode: %s is fitted', async which => {
    await open()
    fireEvent.doubleClick(nodeEl('lib/old.md')!)
    await settled()
    await pressFit()
    await update({ ...sampleReply(), nodes: ['a', 'b', 'c'].map(n => node(`lib/${n}.md`, 'Instruction')), edges: [] })
    await waitFor(() => expect(nodeEl('lib/a.md')).not.toBeNull())
    await settled()
    if (which !== 'that graph') {
      await update({ ...sampleReply(), nodes: ['a', 'b', 'c', 'd'].map(n => node(`lib/${n}.md`, 'Instruction')), edges: [] })
      await waitFor(() => expect(nodeEl('lib/d.md')).not.toBeNull())
      await settled()
    }
    const was = view()
    await pressFit()
    expectAt(view(), was)
  })

  it('the whole graph fitted, and a zoom during a search: cleared, it is the fitted graph again, which an update with another node fits anew', async () => {
    await open()
    search('nested')
    await settled()
    zoomByWheel()
    search('')
    await settled()
    await addNode()
    const was = view()
    await pressFit()
    expectAt(view(), was)
  })

  it('a search that begins before the end of a zoom is told goes back to the user\'s view, not to a fitted graph', async () => {
    await open()
    // d3 tells the end of a turn of the wheel 150 ms later.
    fireEvent.wheel(document.querySelector('.react-flow__pane')!, { deltaY: -200, clientX: 790, clientY: 300 })
    const before = nearMiddle()
    search('nested')
    await settled()
    search('')
    await settled()
    await addNode()
    expectAt(onScreen(before.id), before.at)
  })

  it('other widths that cut a fit short are no pan: an update with another node fits the whole graph again', async () => {
    await open()
    zoomByWheel()
    await pressFitAndLook()
    await widen()
    await addNode()
    const was = view()
    await pressFit()
    expectAt(view(), was)
  })

  it('a right-click during the animation of a fit stops nothing: it is still that fit', async () => {
    await open()
    zoomByWheel()
    await pressFitAndLook()
    const pane = document.querySelector('.react-flow__pane')!
    fireEvent.pointerDown(pane, { button: 2 })
    fireEvent.mouseDown(pane, { button: 2 })
    fireEvent.contextMenu(pane, { button: 2 })
    await widen()
    const was = view()
    await pressFit()
    expectAt(view(), was)
  })

  it('other widths while the view is on its way back from a search: it arrives there', async () => {
    await open()
    zoomByWheel()
    const before = nearMiddle()
    search('s1')
    await settled()
    const from = view()
    search('')
    await waitFor(() => expect(view()).not.toEqual(from))
    await widen()
    expectAt(onScreen(before.id), before.at)
  })

  it('a turn of the wheel during the animation of a fit is the user\'s: the view is kept from there', async () => {
    await open()
    fireEvent.click(nodeEl('lib/nested.preset.yaml')!)
    zoomByWheel()
    await pressFitAndLook()
    zoomByWheel()
    // React Flow's promise of the stopped move resolves some microtasks later, still before any other event or message.
    await act(async () => {})
    const was = onScreen('lib/nested.preset.yaml')
    await widen()
    expectAt(onScreen('lib/nested.preset.yaml'), was)
  })

  it('two updates while hidden and no frame runs: the view follows both', async () => {
    await open()
    fireEvent.click(nodeEl('lib/nested.preset.yaml')!)
    zoomByWheel()
    const was = onScreen('lib/nested.preset.yaml')
    await hide()
    vi.stubGlobal('requestAnimationFrame', () => 1)
    await widen()
    await update(sampleReply())
    await unhide()
    await settled()
    expect(parseFloat(wrapper('lib/p1.preset.yaml')!.style.width)).toBe(96)
    expectAt(onScreen('lib/nested.preset.yaml'), was)
  })

  it('a request that asks for a fit while hidden gets it after other widths too, though the user had zoomed', async () => {
    await open()
    zoomByWheel()
    await hide()
    await ask({ target: null, search: 'nested', fit: false })
    await widen()
    await unhide()
    await settled()
    const was = view()
    // The same search asks for the same fit.
    await ask({ target: null, search: 'neste', fit: false })
    expectAt(view(), was)
  })

  it('a way back from a search while hidden takes the place of the fit that was due', async () => {
    await open()
    zoomByWheel()
    const before = nearMiddle()
    search('s1')
    await settled()
    await hide()
    await ask({ target: null, search: 'nested', fit: false })
    await ask({ target: null, search: '', fit: false })
    await update({ ...sampleReply(), nodes: [...sampleReply().nodes, node('lib/new.md', 'Instruction', { used: null })] })
    await waitFor(() => expect(nodeEl('lib/new.md')).not.toBeNull())
    await unhide()
    await settled()
    expectAt(onScreen(before.id), before.at)
  })

  const openHidden = async (reply = sampleReply(), first = 'lib/skills/s1') => {
    size = { width: 0, height: 0 }
    graphOnce(reply)
    render(<ReferenceGraphSlot slotId="slot-1" />)
    await waitFor(() => expect(nodeEl(first)).not.toBeNull())
  }

  const keep = (view: object) =>
    channel.state.kept.set('slot-1', JSON.stringify({ selected: null, focus: null, query: '', showUnused: true, dimmedKinds: [], ...view }))
  const focusOn = async (id: string) => {
    fireEvent.doubleClick(nodeEl(id)!)
    await settled()
  }
  const selectHook = () => ask({ target: { node: 'lib/hooks/h1', mode: 'select' }, search: null, fit: false })

  // T-406
  it.each(['a viewer mounted anew', 'an update'])('a request ends focus mode while the fit to the chain is still due, from %s: the whole graph is fitted, and an update with other nodes fits it anew', async from => {
    if (from === 'an update') {
      await open()
      await focusOn('lib/old.md')
      await hide()
      await addNodeIn('old.md')
    } else {
      keep({ focus: 'lib/old.md' })
      await openHidden(sampleReply(), 'lib/old.md')
    }
    await selectHook()
    await waitFor(() => expect(document.querySelector('[data-focus-chip]')).toBeNull())
    await unhide()
    await settled()
    await addColumnOfNodes()
    const was = view()
    await pressFit()
    expectAt(view(), was)
  })

  const ALL = true
  const PART = false
  const CHIP = '[data-focus-chip]'
  const FITTED: [by: string, what: boolean, act: () => Promise<unknown>][] = [
    ['the first graph', ALL, () => open()],
    ['the first graph, a kept search', PART, async () => (keep({ query: 'nested' }), open())],
    ['the first graph, a kept search without a match', ALL, async () => (keep({ query: 'zzz' }), open())],
    ['the first graph, a kept focus', PART, async () => (keep({ focus: 'lib/p1.preset.yaml' }), open())],
    ['the first graph, a kept focus whose node is gone', ALL, async () => (keep({ focus: 'lib/gone.md' }), open())],
    ['Fit', ALL, async () => (await open(), zoomByWheel(), pressFit())],
    ['Fit in focus mode', PART, async () => (await open(), await focusOn('lib/p1.preset.yaml'), pressFit())],
    ['Fit during a search', ALL, async () => (await open(), search('nested'), await settled(), pressFit())],
    ['focus mode', PART, async () => (await open(), focusOn('lib/p1.preset.yaml'))],
    ['× on the focus chip', ALL, async () => (await open(), await focusOn('lib/p1.preset.yaml'), fireEvent.click(document.querySelector(CHIP)!))],
    ['a typed search', PART, async () => (await open(), search('nested'))],
    ['a search cleared, no view held', ALL, async () => (await open(), search('nested'), await settled(), await addNode(), search(''))],
    ['a search cleared in focus mode, no view held', PART, async () => (await open(), await focusOn('lib/old.md'), search('old'), await settled(), await addNodeIn('old.md'), search(''))],
    ['an update', ALL, async () => (await open(), addNode())],
    ['an update in focus mode', PART, async () => (await open(), await focusOn('lib/old.md'), addNodeIn('old.md'))],
    ['an update during a search', PART, async () => (await open(), search('nested'), await settled(), addNode())],
    ['an update that leaves no match', ALL, async () => (await open(), search('old'), await settled(), dropNode('lib/old.md'))],
    ['an update that leaves no node, in focus mode', ALL, async () => (await open(), await focusOn('lib/old.md'), update({ ...sampleReply(), nodes: [node('lib/a.md', 'Instruction')], edges: [] }))],
    ['a request to fit', ALL, async () => (await open(), zoomByWheel(), ask({ target: null, search: null, fit: true }))],
    ['a request to fit in focus mode', PART, async () => (await open(), ask({ target: { node: 'lib/old.md', mode: 'focus' }, search: null, fit: true }))],
    ['a request to search', PART, async () => (await open(), ask({ target: null, search: 'nested', fit: false }))],
    ['a request that clears a search, no view held', ALL, async () => (await open(), search('nested'), await settled(), await addNode(), ask({ target: null, search: '', fit: false }))],
    ['a request that ends focus mode, a fit still due', ALL, async () => (keep({ focus: 'lib/old.md' }), await openHidden(sampleReply(), 'lib/old.md'), selectHook())],
    ['the same during a search', PART, async () => (keep({ focus: 'lib/old.md', query: 'h1' }), await openHidden(sampleReply(), 'lib/old.md'), selectHook())],
  ]
  it.each(FITTED)('what was fitted by %s is the whole graph: %j', async (_by, whole, act) => {
    await act()
    await unhide()
    await settled()
    const said = state.last!.fitted
    const was = view()
    const chain = document.querySelector(CHIP) !== null
    await pressFit()
    const same = (['x', 'y', 'zoom'] as const).every(k => Math.abs(view()[k] - was[k]) < 1e-3)
    expect({ said, seen: same && !chain }).toEqual({ said: whole, seen: whole })
  })

  it('a graph nobody has seen yet is fitted after an update that came while nothing else asked for a fit', async () => {
    await openHidden()
    await ask({ target: { node: 'lib/p1.preset.yaml', mode: 'focus' }, search: null, fit: false })
    await ask({ target: { node: 'lib/hooks/h1', mode: 'select' }, search: null, fit: false })
    await update({ ...sampleReply(), nodes: [...sampleReply().nodes, node('agent:new', 'Agent')] })
    await waitFor(() => expect(nodeEl('agent:new')).not.toBeNull())
    await unhide()
    await settled()
    const was = view()
    await pressFit()
    expectAt(view(), was)
  })

  it('a fit of no nodes is over once the canvas is drawn: a search after it goes back to the view before', async () => {
    const reply = { ...sampleReply(), nodes: ['a', 'b'].map(n => node(`lib/${n}.md`, 'Instruction', { used: null })), edges: [] }
    await openHidden(reply, 'lib/a.md')
    fireEvent.click(document.querySelector('[data-unused-toggle]')!)
    await waitFor(() => expect(nodeEl('lib/a.md')).toBeNull())
    fireEvent.click(screen.getByRole('button', { name: 'Fit' }))
    await unhide()
    fireEvent.click(document.querySelector('[data-unused-toggle]')!)
    await waitFor(() => expect(nodeEl('lib/a.md')).not.toBeNull())
    zoomByWheel()
    const was = view()
    search('a')
    await settled()
    search('')
    await settled()
    expectAt(view(), was)
  })

  it('a graph nobody has seen yet is fitted when it is first drawn, after a search and its end too', async () => {
    await openHidden()
    await ask({ target: null, search: 'nested', fit: false })
    await ask({ target: null, search: '', fit: false })
    await unhide()
    await settled()
    const was = view()
    await pressFit()
    expectAt(view(), was)
  })

  it('a hidden item that a request reveals belongs to the fit of a graph nobody has seen yet', async () => {
    await openHidden()
    fireEvent.click(document.querySelector('[data-unused-toggle]')!)
    await waitFor(() => expect(nodeEl('lib/old.md')).toBeNull())
    fireEvent.click(screen.getByRole('button', { name: 'Fit' }))
    await ask({ target: { node: 'lib/old.md', mode: 'select' }, search: null, fit: false })
    await waitFor(() => expect(nodeEl('lib/old.md')).not.toBeNull())
    await unhide()
    await settled()
    const was = view()
    await pressFit()
    expectAt(view(), was)
  })

  it('no NaN reaches the viewport, whatever moves it while the slot is hidden', async () => {
    await open()
    zoomByWheel()
    const bad: View[] = []
    const watch = setInterval(() => {
      if (Object.values(view()).some(Number.isNaN)) bad.push(view())
    }, 1)
    try {
      await hide()
      await widen()
      search('nested')
      search('')
      await settled()
      await ask({ target: null, search: 'nested', fit: false })
      await ask({ target: null, search: '', fit: false })
      await update({ ...sampleReply(), nodes: [...sampleReply().nodes, node('lib/new.md', 'Instruction')] })
      await settled()
      // Drawn again, and a fit is asked for before the browser has reported the size.
      size = { width: 800, height: 600 }
      await pressFit()
      await unhide()
      await settled()
    } finally {
      clearInterval(watch)
    }
    expect(bad).toEqual([])
    expect(Object.values(view()).every(Number.isFinite)).toBe(true)
  })

  it('a structural update while hidden keeps a view the user zoomed', async () => {
    await open()
    fireEvent.click(nodeEl('lib/nested.preset.yaml')!)
    zoomByWheel()
    const was = onScreen('lib/nested.preset.yaml')
    await hide()
    const reply = sampleReply()
    reply.nodes.push(node('agent:aaa', 'Agent', { name: 'a'.repeat(20) }))
    reply.edges.push({ from: 'agent:aaa', to: 'lib/p1.preset.yaml', via: 'attach' })
    await update(reply)
    await waitFor(() => expect(nodeEl('agent:aaa')).not.toBeNull())
    await unhide()
    await settled()
    expectAt(onScreen('lib/nested.preset.yaml'), was)
  })
})

describe('ReferenceGraphSlot — React Flow screen-reader texts', () => {
  const desc = (kind: 'node' | 'edge') => document.querySelector(`[id^="react-flow__${kind}-desc-"]`)?.textContent

  it('the node text names the keys that act on a node here, the edge text is React Flow\'s own; both follow a switch to Korean', async () => {
    graphOnce(sampleReply())
    render(<ReferenceGraphSlot slotId="slot-1" />)
    await waitFor(() => expect(nodeEl('lib/p1.preset.yaml')).not.toBeNull())
    // T-284: the default `referenceGraph` key rows — nothing here moves or deletes a node.
    expect(desc('node')).toBe(
      'Press enter to select a node. Press space or shift+enter to show only that node and what it is linked to.',
    )
    // React Flow 13.0.3's default (@xyflow/system defaultAriaLabelConfig).
    expect(desc('edge')).toBe('Press enter or space to select an edge. You can then press delete to remove it or escape to cancel.')
    try {
      act(() => {
        setLanguage('ko')
      })
      expect(desc('node')).toBe(t('referenceGraph.nodeDescription'))
      expect(desc('edge')).toBe(t('referenceGraph.edgeDescription'))
      expect(desc('node')).toMatch(/[\u{AC00}-\u{D7A3}]/u)
    } finally {
      act(() => {
        setLanguage('en')
      })
    }
  })
})

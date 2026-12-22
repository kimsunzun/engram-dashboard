import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { LibraryReferenceGraphOk } from '../../api/busTypes'
import { setLanguage, t } from '../../i18n'
import { node, sampleReply } from './testing/graphFixtures'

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

// ── Fake show channel: the slot's only way to the shell's referenceGraph.show memory. Like the shell, it hands a queued
//   request only to a registered instance, and the listener is ready only when `listening` resolves. ──
const channel = vi.hoisted(() => {
  const state = {
    requests: new Map<string, () => void>(),
    registered: new Set<string>(),
    queued: [] as unknown[],
    listening: Promise.resolve() as Promise<void>,
  }
  return {
    state,
    register: vi.fn(async (slot: string, instance: string) => {
      state.registered.add(`${slot}:${instance}`)
    }),
    unregister: vi.fn(async (slot: string, instance: string) => {
      state.registered.delete(`${slot}:${instance}`)
    }),
    touch: vi.fn(async () => {}),
    take: vi.fn(async (slot: string, instance: string) =>
      state.registered.has(`${slot}:${instance}`) ? (state.queued.shift() ?? null) : null,
    ),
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

import ReferenceGraphSlot from './ReferenceGraphSlot'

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
  fake.busCommand.mockReset()
  fake.library.clear()
  channel.state.requests.clear()
  channel.state.registered.clear()
  channel.state.queued.length = 0
  channel.state.listening = Promise.resolve()
  for (const fn of [channel.register, channel.unregister, channel.touch, channel.onRequest, channel.take]) fn.mockClear()
})

afterEach(() => {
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

describe('ReferenceGraphSlot — React Flow screen-reader texts', () => {
  const desc = (kind: 'node' | 'edge') => document.querySelector(`[id^="react-flow__${kind}-desc-"]`)?.textContent

  it("keep React Flow's English wording, then follow a switch to Korean", async () => {
    graphOnce(sampleReply())
    render(<ReferenceGraphSlot slotId="slot-1" />)
    await waitFor(() => expect(nodeEl('lib/p1.preset.yaml')).not.toBeNull())
    // React Flow 13.0.3's defaults (@xyflow/system defaultAriaLabelConfig), so English output is unchanged.
    expect(desc('node')).toBe(
      'Press enter or space to select a node. You can then use the arrow keys to move the node around. Press delete to remove it and escape to cancel.',
    )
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

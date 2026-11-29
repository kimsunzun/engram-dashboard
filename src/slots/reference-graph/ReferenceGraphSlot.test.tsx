import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { LibraryReferenceGraphOk } from '../../api/busTypes'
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
  it('fetches the graph and draws every node with the toolbar', async () => {
    graphOnce(sampleReply())
    render(<ReferenceGraphSlot />)
    expect(screen.getByRole('toolbar', { name: '참조 그래프 도구' })).toBeTruthy()
    await waitFor(() => expect(nodeEl('lib/p1.preset.yaml')).not.toBeNull())
    for (const n of sampleReply().nodes) expect(nodeEl(n.id)).not.toBeNull()
    expect(fake.busCommand).toHaveBeenCalledWith('library.referenceGraph', {})
    for (const label of ['에이전트', '프리셋', '지시서', '스킬', '훅', '설정', '폴더', '미사용']) {
      expect(screen.getByRole('button', { name: label }).getAttribute('aria-pressed')).toBe('true')
    }
    expect(screen.getByRole('searchbox', { name: '이름으로 찾기' })).toBeTruthy()
  })

  it('marks a node holding a problem and a node in an unusable mount', async () => {
    const reply = sampleReply()
    reply.nodes.push(node('lib/gone.md', 'Missing'))
    reply.nodes.push(node('down/x.md', 'Instruction', { mount: 'down', problem: { code: 'library-unavailable', args: { mount: 'down', message: 'm' } } }))
    reply.edges.push({ from: 'lib/p2.preset.yaml', to: 'lib/gone.md', via: 'item', problem: { code: 'not-found', args: {} } })
    reply.unavailable = [{ mount: 'down', state: 'missing', why: 'gone' }]
    graphOnce(reply)
    render(<ReferenceGraphSlot />)
    await waitFor(() => expect(nodeEl('lib/p2.preset.yaml')).not.toBeNull())
    expect(nodeEl('lib/p2.preset.yaml')!.querySelector('[data-problem-badge]')).not.toBeNull()
    expect(nodeEl('lib/p1.preset.yaml')!.querySelector('[data-problem-badge]')).toBeNull()
    expect(nodeEl('down/x.md')!.textContent).toContain('마운트 없음')
    expect(nodeEl('down/x.md')!.querySelector('[data-problem-badge]')).toBeNull()
  })

  it('a click dims the nodes that are not direct neighbours', async () => {
    graphOnce(sampleReply())
    render(<ReferenceGraphSlot />)
    await waitFor(() => expect(nodeEl('lib/p1.preset.yaml')).not.toBeNull())
    fireEvent.click(nodeEl('lib/p1.preset.yaml')!)
    await waitFor(() => expect(nodeEl('lib/hooks/h1')!.dataset.dimmed).toBe('true'))
    expect(nodeEl('lib/p1.preset.yaml')!.dataset.selected).toBe('true')
    expect(nodeEl('agent:alpha')!.dataset.dimmed).toBe('false')
  })

  it('keyboard on a focused node: Enter selects, Space and Shift+Enter enter focus mode', async () => {
    graphOnce(sampleReply())
    render(<ReferenceGraphSlot />)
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
    render(<ReferenceGraphSlot />)
    await waitFor(() => expect(nodeEl('agent:alpha')).not.toBeNull())
    fireEvent.click(screen.getByRole('button', { name: '새로고침' }))
    await waitFor(() => expect(fake.busCommand).toHaveBeenCalledWith('library.refresh', {}))
    const names = new Set(fake.busCommand.mock.calls.map(c => c[0]))
    expect([...names].sort()).toEqual(['library.referenceGraph', 'library.refresh'])
  })

  it('a rev-only update flashes the node and keeps its position', async () => {
    graphOnce(sampleReply())
    render(<ReferenceGraphSlot />)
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
    render(<ReferenceGraphSlot />)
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
    render(<ReferenceGraphSlot />)
    await waitFor(() => expect(nodeEl('lib/p2.preset.yaml')).not.toBeNull())
    fireEvent.mouseEnter(nodeEl('lib/p2.preset.yaml')!.closest('.react-flow__node')!, { clientX: 10, clientY: 10 })
    const tip = await screen.findByRole('tooltip')
    expect(tip.querySelectorAll('.rg-popup-problem')).toHaveLength(8)
    expect(tip.textContent).toContain('외 2개')
  })

  it('shows a node tooltip in the document body, outside the slot', async () => {
    graphOnce(sampleReply())
    const { container } = render(<ReferenceGraphSlot />)
    await waitFor(() => expect(nodeEl('lib/CLAUDE.md')).not.toBeNull())
    fireEvent.mouseEnter(nodeEl('lib/CLAUDE.md')!.closest('.react-flow__node')!, { clientX: 10, clientY: 10 })
    const tip = await screen.findByRole('tooltip')
    expect(tip.textContent).toContain('lib/CLAUDE.md')
    expect(container.contains(tip)).toBe(false)
    expect(tip.parentElement).toBe(document.body)
  })
})

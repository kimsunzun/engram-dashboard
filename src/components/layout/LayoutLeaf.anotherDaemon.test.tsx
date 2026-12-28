// A phone was given another PC (ADR-0554): the slots that keep what they read by themselves start anew; a restart of the same daemon leaves them.

import { act, cleanup, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import type { LayoutNode } from '../../api/layoutTypes'

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async () => undefined) }))
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => vi.fn()) }))
vi.mock('../../api/clientFactory', () => ({
  agentClient: { connectionState: 'down', onConnectionStateChange: () => () => {} },
  getAgentClient: vi.fn(),
}))
const { standIn } = vi.hoisted(() => {
  let mounts = 0
  return {
    /** A slot that shows which mount of it this is. */
    standIn: (useState: typeof import('react').useState) => ({
      default: function StandIn() {
        const [mount] = useState(() => ++mounts)
        return <p data-testid="slot">{mount}</p>
      },
    }),
  }
})
vi.mock('../../slots/library/LibrarySlot', async () => standIn((await import('react')).useState))
vi.mock('../../slots/reference-graph/ReferenceGraphSlot', async () => standIn((await import('react')).useState))
vi.mock('../../slots/agent-presets/AgentPresetsSlot', async () => standIn((await import('react')).useState))

import { useAgentStore } from '../../store/agentStore'
import ViewLayoutRenderer from './ViewLayoutRenderer'

type Content = Extract<LayoutNode, { type: 'slot' }>['content']

beforeEach(() => useAgentStore.setState({ agents: [], agentsLoaded: true, profiles: [], profilesLoaded: true }))
afterEach(cleanup)

it.each<[string, Content]>([
  ['the library', { type: 'library', number: 1 } as Content],
  ['the reference graph', { type: 'reference_graph' } as Content],
  ["an agent's presets", { type: 'agent_presets', agent_id: 'a' } as Content],
])('%s starts anew with another daemon, not with new lists of the same one', (_name, content) => {
  render(<ViewLayoutRenderer node={{ type: 'slot', id: 's1', content }} focusedSlotId={null} />)
  const first = screen.getByTestId('slot').textContent
  act(() => useAgentStore.getState().setAgents([]))
  act(() => useAgentStore.getState().setProfiles([]))
  expect(screen.getByTestId('slot').textContent).toBe(first)
  act(() => useAgentStore.getState().daemonReplaced())
  expect(screen.getByTestId('slot').textContent).not.toBe(first)
})

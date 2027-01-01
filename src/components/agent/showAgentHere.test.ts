// The three places a tap can open an agent in and what a refused step leaves, against the real view store with the shell faked at `invoke`.

import { beforeEach, describe, expect, it, vi } from 'vitest'

import type { LayoutNode, ViewSnapshot } from '../../api/layoutTypes'

const shell = vi.hoisted(() => ({ calls: [] as unknown[][], answers: {} as Record<string, () => unknown> }))
vi.mock('@tauri-apps/api/core', () => ({
  invoke: async (name: string, args: unknown) => {
    shell.calls.push([name, args])
    return shell.answers[name]?.()
  },
}))
vi.mock('@tauri-apps/api/event', () => ({ listen: async () => () => {} }))

import { useViewStore } from '../../store/viewStore'
import { showAgentHere } from './showAgentHere'

const agentSlot = (id: string, agent_id: string): LayoutNode => ({ type: 'slot', id, content: { type: 'agent', agent_id } })
const TREE: LayoutNode = { type: 'slot', id: 'tree', content: { type: 'agent_list' } }
const EMPTY: LayoutNode = { type: 'slot', id: 'fresh', content: { type: 'empty' } }

const snapshot = (view_id: string, layout: LayoutNode): ViewSnapshot => ({
  view_id,
  layout,
  focused_slot_id: null,
  slot_rects: [],
  split_rects: [],
  ratio_min: 0.1,
  ratio_max: 0.9,
  expanded: false,
  foreign_slots: [],
  slot_generations: [],
  slot_spatial: [],
  version: 1,
})

/** This window with one tab per layout, the first in front. */
function tabs(...layouts: [string, LayoutNode][]): void {
  useViewStore.setState({
    layouts: {},
    windows: {
      main: { windowId: 'main', number: 1, version: 1, active: layouts[0][0], tabs: layouts.map(([id]) => ({ id, name: id, named: false, expanded: false })) },
    },
  })
  for (const [id, layout] of layouts) useViewStore.getState().applyLayoutUpdated(snapshot(id, layout))
}

beforeEach(() => {
  shell.calls = []
  shell.answers = { create_tab: () => 'new', get_view: () => snapshot('new', EMPTY) }
})

describe('showAgentHere', () => {
  it('goes to the tab and slot that show the agent already, though this tab has room', async () => {
    tabs(['here', EMPTY], ['there', { type: 'split', id: 's', dir: 'left_right', ratio: 0.5, a: TREE, b: agentSlot('shows', 'a1') }])
    await expect(showAgentHere('a1')).resolves.toBe(true)
    expect(shell.calls).toEqual([
      ['switch_tab', { window: 'main', view: 'there' }],
      ['focus_slot', { viewId: 'there', slotId: 'shows' }],
    ])
  })

  it('takes the tab in front when that one shows it too', async () => {
    tabs(['here', agentSlot('mine', 'a1')], ['there', agentSlot('shows', 'a1')])
    await showAgentHere('a1')
    expect(shell.calls).toEqual([['focus_slot', { viewId: 'here', slotId: 'mine' }]])
  })

  it('else takes the slot "Open" would take in this tab', async () => {
    tabs(['here', { type: 'split', id: 's', dir: 'left_right', ratio: 0.5, a: TREE, b: EMPTY }], ['there', agentSlot('other', 'a2')])
    await showAgentHere('a1')
    expect(shell.calls).toEqual([['assign_agent', { viewId: 'here', slotId: 'fresh', agentId: 'a1', keepTerminal: true, letGo: null }]])
  })

  it('else makes a new tab of this window that shows it', async () => {
    tabs(['here', TREE])
    await showAgentHere('a1')
    expect(shell.calls).toEqual([
      ['create_tab', { window: 'main', name: null }],
      ['get_view', { viewId: 'new' }],
      ['assign_agent', { viewId: 'new', slotId: 'fresh', agentId: 'a1', keepTerminal: true, letGo: null }],
    ])
  })

  it.each(['get_view', 'assign_agent'])('a refused %s in the new tab: back to the tab before, the new one closed if still empty, the refusal passed on', async step => {
    tabs(['here', TREE])
    shell.answers[step] = () => Promise.reject(`${step} refused`)
    await expect(showAgentHere('a1')).rejects.toBe(`${step} refused`)
    expect(shell.calls.slice(-2)).toEqual([
      ['switch_tab_if', { window: 'main', view: 'here', expect: 'new' }],
      ['close_tab', { window: 'main', view: 'new', onlyIfEmpty: true }],
    ])
  })

  it('a refused new tab closes nothing', async () => {
    tabs(['here', TREE])
    shell.answers.create_tab = () => Promise.reject('no')
    await expect(showAgentHere('a1')).rejects.toBe('no')
    expect(shell.calls).toEqual([['create_tab', { window: 'main', name: null }]])
  })

  it('answers false while this window does not know its tab', async () => {
    useViewStore.setState({ layouts: {}, windows: {} })
    await expect(showAgentHere('a1')).resolves.toBe(false)
    expect(shell.calls).toEqual([])
  })
})

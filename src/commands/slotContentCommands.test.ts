// ADR-0067 / ADR-0064/0065

import { beforeEach, describe, expect, it, vi } from 'vitest'

// slotContentCommands imports clientFactory at top level → mocked for headless.
vi.mock('../api/clientFactory', () => ({
  agentClient: { spawnAgent: vi.fn(), killAgent: vi.fn() },
  getAgentClient: vi.fn(),
}))

const screenMock = vi.hoisted(() => ({ run: vi.fn(async (..._args: unknown[]) => ({ reused: false })) }))
vi.mock('../api/libraryScreenCommand', () => ({
  runLibraryScreenCommand: (...args: unknown[]) => screenMock.run(...args),
}))

import './slotContentCommands' // side-effect: register + registerSlotMenu
import { getCommand, run } from './registry'
import { buildSlotMenu } from './slotMenu'
import { useMonitoringPickerStore } from '../store/monitoringPickerStore'
import { useViewStore } from '../store/viewStore'

beforeEach(() => {
  useMonitoringPickerStore.setState({ target: null })
})

describe('slot.assignRunningAgent registration·routing (ADR-0067)', () => {
  it('is registered in the registry', () => {
    expect(getCommand('slot.assignRunningAgent')).toBeDefined()
    // A literal expected value — comparing with t('agent.monitor') makes production and assert both read en.ts, which is circular (a wrong
    //   value passes too). Pinning the string that actually goes on screen catches a regression of the en.ts value.
    expect(getCommand('slot.assignRunningAgent')!.title()).toBe('Monitor agent')
  })

  it('run(ctx) calls monitoringPickerStore.open with the right-clicked slot coordinates', () => {
    run('slot.assignRunningAgent', { viewId: 'view-1', slotId: 'slot-9' })
    expect(useMonitoringPickerStore.getState().target).toEqual({ viewId: 'view-1', slotId: 'slot-9' })
  })

  it('without viewId/slotId → throw (requireCoords fail-loud) + store unchanged', () => {
    expect(() => run('slot.assignRunningAgent', {})).toThrow(/viewId required/)
    expect(() => run('slot.assignRunningAgent', { viewId: 'v' })).toThrow(/slotId required/)
    expect(useMonitoringPickerStore.getState().target).toBeNull()
  })
})

describe('slot menu contributions — visibility hideOn (ADR-0067)', () => {
  const allIds = (contentType: Parameters<typeof buildSlotMenu>[0]): string[] => {
    const flat: string[] = []
    for (const item of buildSlotMenu(contentType)) {
      flat.push(item.id)
      if (item.children) for (const c of item.children) flat.push(c.id)
    }
    return flat
  }

  it('"Monitor agent" shows on empty·agent slots', () => {
    expect(allIds('empty')).toContain('slot.assignRunningAgent')
    expect(allIds('agent')).toContain('slot.assignRunningAgent')
  })

  it('source slots (agent_list), the usage slot and the reference graph slot drop it through hideOn', () => {
    expect(allIds('agent_list')).not.toContain('slot.assignRunningAgent')
    expect(allIds('usage')).not.toContain('slot.assignRunningAgent')
    expect(allIds('reference_graph')).not.toContain('slot.assignRunningAgent')
  })

  // ADR-0462: the settings slot is UI itself — placing an agent "here" means nothing.
  it('the settings slot drops it through hideOn', () => {
    expect(allIds('settings')).not.toContain('slot.assignRunningAgent')
  })
})

describe('slot.fill.referenceGraph (ADR-0428)', () => {
  it('is titled with the literal English label and places reference_graph at the given coordinates', async () => {
    expect(getCommand('slot.fill.referenceGraph')!.title()).toBe('Open reference graph')
    const setSlotContent = vi.fn(async () => undefined)
    useViewStore.setState({ setSlotContent })
    await run('slot.fill.referenceGraph', { viewId: 'view-1', slotId: 'slot-2' })
    expect(setSlotContent).toHaveBeenCalledWith('view-1', 'slot-2', { type: 'reference_graph' })
  })

  it('without coordinates → throw', () => {
    expect(() => run('slot.fill.referenceGraph', { slotId: 's' })).toThrow(/viewId required/)
  })
})

describe('spawn cleanup — "Create" removal regression (ADR-0067)', () => {
  it('the empty "New content" submenu has only tree · usage · reference graph · Library 1–4 (Create removed)', () => {
    const container = buildSlotMenu('empty').find(i => i.id === 'container:slot.newContent')
    expect(container).toBeDefined()
    const childIds = container!.children!.map(c => c.id)
    expect(childIds).toEqual([
      'slot.fill.agentList',
      'slot.fill.usage',
      'slot.fill.referenceGraph',
      'slot.fill.library1',
      'slot.fill.library2',
      'slot.fill.library3',
      'slot.fill.library4',
    ])
    expect(childIds).not.toContain('slot.createAgentHere')
  })
})

describe('slot.fill.library1–4 (ADR-0428)', () => {
  beforeEach(() => {
    screenMock.run.mockClear()
  })

  it('each is titled "Library <n>"', () => {
    expect([1, 2, 3, 4].map(n => getCommand(`slot.fill.library${n}`)!.title())).toEqual([
      'Library 1',
      'Library 2',
      'Library 3',
      'Library 4',
    ])
  })

  it("sends the shell's slot.openUnique for its number into the right-clicked area", async () => {
    await run('slot.fill.library3', { viewId: 'view-1', slotId: 'slot-2' })
    expect(screenMock.run).toHaveBeenCalledWith('slot.openUnique', {
      content: 'Library',
      number: 3,
      view_id: 'view-1',
      slot_id: 'slot-2',
    })
  })

  it('a refusal reaches the caller', async () => {
    screenMock.run.mockRejectedValueOnce(new Error('CONFLICT: no UI'))
    await expect(run('slot.fill.library1', { viewId: 'v', slotId: 's' })).rejects.toThrow('CONFLICT: no UI')
  })

  it('without coordinates → throw, nothing sent', async () => {
    await expect(run('slot.fill.library1', { slotId: 's' })).rejects.toThrow(/viewId required/)
    expect(screenMock.run).not.toHaveBeenCalled()
  })
})

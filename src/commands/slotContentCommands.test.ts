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
import { uuidOf } from './testing/uuidOf'

const [SLOT_2, SLOT_9, VIEW_1] = ['slot-2', 'slot-9', 'view-1'].map(uuidOf)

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
    run('slot.assignRunningAgent', { viewId: VIEW_1, slotId: SLOT_9 })
    expect(useMonitoringPickerStore.getState().target).toEqual({ viewId: VIEW_1, slotId: SLOT_9 })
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

  it('the library and agent preset slots drop it through hideOn', () => {
    expect(allIds('library')).not.toContain('slot.assignRunningAgent')
    expect(allIds('agent_presets')).not.toContain('slot.assignRunningAgent')
  })
})

describe('slot.fill.referenceGraph (ADR-0428)', () => {
  it('is titled with the literal English label and places reference_graph at the given coordinates', async () => {
    expect(getCommand('slot.fill.referenceGraph')!.title()).toBe('Open reference graph')
    const setSlotContent = vi.fn(async () => undefined)
    useViewStore.setState({ setSlotContent })
    await run('slot.fill.referenceGraph', { viewId: VIEW_1, slotId: SLOT_2 })
    expect(setSlotContent).toHaveBeenCalledWith(VIEW_1, SLOT_2, { type: 'reference_graph' })
  })

  it('without coordinates → throw', () => {
    expect(() => run('slot.fill.referenceGraph', { slotId: 's' })).toThrow(/viewId required/)
  })
})

describe('spawn cleanup — "Create" removal regression (ADR-0067)', () => {
  it('the empty "New content" submenu has only tree · usage · reference graph · Library (Create removed)', () => {
    const container = buildSlotMenu('empty').find(i => i.id === 'container:slot.newContent')
    expect(container).toBeDefined()
    const childIds = container!.children!.map(c => c.id)
    expect(childIds).toEqual([
      'slot.fill.agentList',
      'slot.fill.usage',
      'slot.fill.referenceGraph',
      'container:slot.newContent.library',
    ])
    expect(childIds).not.toContain('slot.createAgentHere')
  })
})

// ADR-0514: Library 1–4 fold one level deeper, under New content › Library.
describe('New content › Library (ADR-0514)', () => {
  const libraryContainer = () =>
    buildSlotMenu('empty')
      .find(i => i.id === 'container:slot.newContent')!
      .children!.find(c => c.id === 'container:slot.newContent.library')

  it('is titled "Library" and holds Library 1–4 in number order, keeping their command titles', () => {
    const library = libraryContainer()
    expect(library).toBeDefined()
    expect(library!.title).toBe('Library')
    expect(library!.children!.map(c => [c.id, c.title])).toEqual([
      ['slot.fill.library1', 'Library 1'],
      ['slot.fill.library2', 'Library 2'],
      ['slot.fill.library3', 'Library 3'],
      ['slot.fill.library4', 'Library 4'],
    ])
  })

  it('its rows run the same registry commands the LLM calls', async () => {
    await libraryContainer()!.children![1].run({ viewId: VIEW_1, slotId: SLOT_2 })
    expect(screenMock.run).toHaveBeenCalledWith('libraryView.open', { number: 2, view_id: VIEW_1, slot_id: SLOT_2 })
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

  it("sends the shell's libraryView.open for its number into the right-clicked area", async () => {
    await run('slot.fill.library3', { viewId: VIEW_1, slotId: SLOT_2 })
    expect(screenMock.run).toHaveBeenCalledWith('libraryView.open', {
      number: 3,
      view_id: VIEW_1,
      slot_id: SLOT_2,
    })
  })

  it('a refusal reaches the caller', async () => {
    screenMock.run.mockRejectedValueOnce(new Error('CONFLICT: no UI'))
    await expect(run('slot.fill.library1', { viewId: VIEW_1, slotId: SLOT_2 })).rejects.toThrow('CONFLICT: no UI')
  })

  it('without coordinates → throw, nothing sent', async () => {
    await expect(run('slot.fill.library1', { slotId: 's' })).rejects.toThrow(/viewId required/)
    expect(screenMock.run).not.toHaveBeenCalled()
  })
})

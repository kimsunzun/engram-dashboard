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

import './slotCommands' // side-effect: the slot's own entries
import './slotExpandCommands'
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

  // ADR-0603: an agent there would end the program in it.
  it('a plain terminal has the slot\'s own entries only: split, expand, pop out, empty, close', () => {
    expect(allIds('terminal')).toEqual(['slot.split.topBottom', 'slot.split.leftRight', 'slot.toggleExpand', 'slot.popout', 'slot.empty', 'slot.close'])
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
    await run('slot.fill.referenceGraph', { viewId: 'view-1', slotId: 'slot-2' })
    expect(setSlotContent).toHaveBeenCalledWith('view-1', 'slot-2', { type: 'reference_graph' })
  })

  it('without coordinates → throw', () => {
    expect(() => run('slot.fill.referenceGraph', { slotId: 's' })).toThrow(/viewId required/)
  })
})

describe('spawn cleanup — "Create" removal regression (ADR-0067)', () => {
  it('the empty "New content" submenu has only tree · usage · Terminal (a submenu, on a phone one row) · reference graph · Library (Create removed)', () => {
    const container = buildSlotMenu('empty').find(i => i.id === 'container:slot.newContent')
    expect(container).toBeDefined()
    const childIds = container!.children!.map(c => c.id)
    expect(childIds).toEqual([
      'slot.fill.agentList',
      'slot.fill.usage',
      'container:slot.newContent.terminal',
      'slot.fill.openTerminal',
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
    await libraryContainer()!.children![1].run({ viewId: 'view-1', slotId: 'slot-2' })
    expect(screenMock.run).toHaveBeenCalledWith('libraryView.open', { number: 2, view_id: 'view-1', slot_id: 'slot-2' })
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
    await run('slot.fill.library3', { viewId: 'view-1', slotId: 'slot-2' })
    expect(screenMock.run).toHaveBeenCalledWith('libraryView.open', {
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

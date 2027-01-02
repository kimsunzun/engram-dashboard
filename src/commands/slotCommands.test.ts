//
// Strategy: the actions of viewStore.getState() are injected as hoisted spies (the command calls getState().split(...)).
//   agentClient·the folder picker (pickFolder) are stubbed too. registry/slotMenu are the real modules (the registration side effect is observed).

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const vs = vi.hoisted(() => ({
  split: vi.fn(async () => 'new'),
  closeSlot: vi.fn(async () => undefined),
  assignAgent: vi.fn(async () => undefined),
  setSlotContent: vi.fn(async () => undefined),
  moveSlotToWindow: vi.fn(async () => ({ window: 'w', tab: 't', window_id: 'id', number: 2 })),
}))
vi.mock('../store/viewStore', () => ({
  useViewStore: { getState: () => vs },
}))

const clientMock = vi.hoisted(() => ({
  spawnAgent: vi.fn(async (): Promise<unknown> => ({ agent: { id: 'spawned' }, notices: [], noticeToken: null, noticesChanged: false })),
  killAgent: vi.fn(async (): Promise<unknown> => undefined),
}))
vi.mock('../api/clientFactory', () => ({
  agentClient: {
    spawnAgent: (...a: unknown[]) => clientMock.spawnAgent(...(a as [])),
    killAgent: (...a: unknown[]) => clientMock.killAgent(...(a as [])),
  },
  getAgentClient: vi.fn(),
}))

const pickMock = vi.hoisted(() => ({ pickFolder: vi.fn(async (_title: string) => null as string | null) }))
vi.mock('../api/localOs', () => ({
  pickFolder: (title: string) => pickMock.pickFolder(title),
}))

const libraryMock = vi.hoisted(() => ({ runLibraryScreenCommand: vi.fn(async (_name: string, _args: unknown) => ({ reused: false })) }))
vi.mock('../api/libraryScreenCommand', () => libraryMock)

import './slotCommands' // side-effect register
import './slotContentCommands' // side-effect register
import './agentCommands' // side-effect register — the agent tree slot's items
import { stopQuestion } from '../components/agent/stopAgent'
import { setLanguage, t } from '../i18n'
import { __resetKeyFailuresForTest, keyFailures } from '../keymap/keyFailures'
import { fireAndForget } from './dispatch'
import { list, run, runAsHuman } from './registry'
import { askedLeave, register as registerPanel } from '../slots/settings/leaveCheck'
import { buildSlotMenu } from './slotMenu'
import { uuidOf } from './testing/uuidOf'

const [S1, V1] = ['s1', 'v1'].map(uuidOf)

const CTX = { viewId: V1, slotId: S1 }

beforeEach(() => {
  vs.split.mockClear(); vs.closeSlot.mockClear(); vs.assignAgent.mockClear()
  vs.setSlotContent.mockClear(); vs.moveSlotToWindow.mockClear()
  clientMock.spawnAgent.mockClear(); clientMock.killAgent.mockClear()
  pickMock.pickFolder.mockClear(); pickMock.pickFolder.mockResolvedValue(null)
  libraryMock.runLibraryScreenCommand.mockClear()
  __resetKeyFailuresForTest()
})
afterEach(() => vi.restoreAllMocks())

describe('common slot ops (slotCommands) routing', () => {
  // ★Label↔command↔direction wiring (ADR-0140)★: `Split horizontally` (slot.split.topBottom) → top/bottom. The label render layer is
  //   caught by ViewLayoutRenderer.test; here the command id → direction value is pinned.
  it('slot.split.topBottom → split(viewId, slotId, top_bottom)', () => {
    run('slot.split.topBottom', CTX)
    expect(vs.split).toHaveBeenCalledWith(V1, S1, 'top_bottom')
  })
  it('slot.split.leftRight → split(viewId, slotId, left_right)', () => {
    run('slot.split.leftRight', CTX)
    expect(vs.split).toHaveBeenCalledWith(V1, S1, 'left_right')
  })
  it('slot.popout → moveSlotToWindow(viewId, slotId)', () => {
    run('slot.popout', CTX)
    expect(vs.moveSlotToWindow).toHaveBeenCalledWith(V1, S1)
  })
  it('slot.empty → setSlotContent(…,{type:empty})', () => {
    run('slot.empty', CTX)
    expect(vs.setSlotContent).toHaveBeenCalledWith(V1, S1, { type: 'empty' })
  })
  it('slot.close → closeSlot(viewId, slotId)', () => {
    run('slot.close', CTX)
    expect(vs.closeSlot).toHaveBeenCalledWith(V1, S1)
  })
  it('viewId/slotId missing → throw (loud fail before side effects)', () => {
    expect(() => run('slot.split.topBottom', { slotId: S1 })).toThrow(/viewId/)
    expect(() => run('slot.close', { viewId: V1 })).toThrow(/slotId/)
    expect(vs.split).not.toHaveBeenCalled()
    expect(vs.closeSlot).not.toHaveBeenCalled()
  })
})

describe("'*' common contributions (every slot)", () => {
  it('the 5 common items attach to any content as the slot-ops group', () => {
    const ids = buildSlotMenu('agent').map(i => i.id)
    for (const id of ['slot.split.topBottom', 'slot.split.leftRight', 'slot.popout', 'slot.empty', 'slot.close']) {
      expect(ids).toContain(id)
    }
  })
})

describe('core content (slotContentCommands) routing', () => {
  it('slot.fill.agentList → setSlotContent(…,{type:agent_list})', () => {
    run('slot.fill.agentList', CTX)
    expect(vs.setSlotContent).toHaveBeenCalledWith(V1, S1, { type: 'agent_list' })
  })
  it('slot.fill.usage → setSlotContent(…,{type:usage, both vendors on})', () => {
    run('slot.fill.usage', CTX)
    expect(vs.setSlotContent).toHaveBeenCalledWith(V1, S1, { type: 'usage', show_claude: true, show_codex: true })
  })
  it('the removed PC list slot has no fill command — no command, so the peers kind is never written from here', () => {
    expect(() => run('slot.fill.peers', CTX)).toThrow(/unknown command id: 'slot\.fill\.peers'/)
    expect(vs.setSlotContent).not.toHaveBeenCalled()
  })

  it('slot.createAgentHere: cwd picked in the shell folder picker → spawnAgent → assignAgent(viewId, slotId, id)', async () => {
    pickMock.pickFolder.mockResolvedValue('C:/picked')
    const row = { code: 'folder-listing-partial', args: { folder: 'D:/big' }, line: null, text: 'Notice: …' }
    clientMock.spawnAgent.mockResolvedValueOnce({ agent: { id: 'brand-new' }, notices: [row], noticeToken: null, noticesChanged: false })
    const info = vi.spyOn(console, 'info').mockImplementation(() => {})
    // ADR-0491 · failure-reporting rule e: the LLM caller reads the notice rows a person sees, once the agent is placed.
    await expect(run('slot.createAgentHere', CTX)).resolves.toEqual({ agent: { id: 'brand-new' }, notices: [row] })
    info.mockRestore()
    expect(pickMock.pickFolder).toHaveBeenCalledWith('Select agent working directory')
    expect(clientMock.spawnAgent).toHaveBeenCalledWith('C:/picked', 'claude')
    expect(vs.assignAgent).toHaveBeenCalledWith(V1, S1, 'brand-new')
  })
  it('slot.createAgentHere: picker cancelled (null) → no spawn/assign (no-op)', async () => {
    pickMock.pickFolder.mockResolvedValue(null)
    await run('slot.createAgentHere', CTX)
    expect(clientMock.spawnAgent).not.toHaveBeenCalled()
    expect(vs.assignAgent).not.toHaveBeenCalled()
  })

  it('agent.kill → killAgent(ctx.agentId)', () => {
    run('agent.kill', { agentId: 'a9' })
    expect(clientMock.killAgent).toHaveBeenCalledWith('a9')
  })
  // ADR-0576: only a person is asked, and only while the agent works.
  it('agent.kill from a program: one request without a condition', async () => {
    await run('agent.kill', { agentId: 'a9' }, { human: true })
    expect(clientMock.killAgent.mock.calls).toEqual([['a9']])
    expect(stopQuestion()).toBeNull()
  })
  it('agent.kill from a person: asks while the agent works, and [Cancel] is no failure', async () => {
    clientMock.killAgent.mockResolvedValueOnce({ reason: 'working', epoch: 7 })
    const stop = runAsHuman('agent.kill', { agentId: 'a9' }) as Promise<unknown>
    await vi.waitFor(() => expect(stopQuestion()).not.toBeNull())
    expect(clientMock.killAgent.mock.calls).toEqual([['a9', { unlessWorking: true }]])
    stopQuestion()!.answer(false)
    await expect(stop).resolves.toBeUndefined()
    expect(clientMock.killAgent).toHaveBeenCalledTimes(1)
  })
  it('agent.kill from a person: an agent started again meanwhile is said, by the place that shows a failed click', async () => {
    clientMock.killAgent.mockResolvedValueOnce({ reason: 'working', epoch: 7 }).mockResolvedValueOnce({ reason: 'replaced', epoch: 8 })
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    fireAndForget('agent.kill', { agentId: 'a9' })
    await vi.waitFor(() => expect(stopQuestion()).not.toBeNull())
    stopQuestion()!.answer(true)
    await vi.waitFor(() => expect(keyFailures()).toHaveLength(1))
    expect(keyFailures()[0]).toMatchObject({ commandId: 'agent.kill', message: t('agent.stopReplaced') })
    warn.mockRestore()
  })
  it('agent.kill: agentId missing → throw', () => {
    expect(() => run('agent.kill', {})).toThrow(/agentId/)
    expect(clientMock.killAgent).not.toHaveBeenCalled()
  })

  it('empty content menu top level = Monitor agent → New content (container) → horizontal/vertical split → pop out → close (ADR-0067/0065 trim · ADR-0228)', () => {
    const items = buildSlotMenu('empty')
    expect(items.map(i => i.id)).toEqual([
      'slot.assignRunningAgent',
      'container:slot.newContent',
      'slot.split.topBottom',
      'slot.split.leftRight',
      'slot.popout',
      'slot.close',
    ])
    // ADR-0067: "Create" is left out — spawning belongs to the tree.
    expect(items[1].children?.map(c => c.id)).toEqual([
      'slot.fill.agentList',
      'slot.fill.usage',
      'slot.fill.referenceGraph',
      'container:slot.newContent.library',
    ])
    // ADR-0514: Library 1–4 one level deeper.
    expect(items[1].children?.[3].children?.map(c => c.id)).toEqual([
      'slot.fill.library1',
      'slot.fill.library2',
      'slot.fill.library3',
      'slot.fill.library4',
    ])
    expect(items[1].children?.map(c => c.id)).not.toContain('slot.createAgentHere')
    expect(items.map(i => i.id)).not.toContain('slot.empty')
  })

  it('§5 unchanged: the folded slot.fill.* are still directly runnable through the registry', () => {
    run('slot.fill.agentList', CTX)
    run('slot.fill.usage', CTX)
    expect(vs.setSlotContent).toHaveBeenCalledWith(V1, S1, { type: 'agent_list' })
    expect(vs.setSlotContent).toHaveBeenCalledWith(V1, S1, { type: 'usage', show_claude: true, show_codex: true })
  })
  it('agent content menu = Monitor agent (order 5) → Kill (order 10), in that order (ADR-0067)', () => {
    const items = buildSlotMenu('agent')
    expect(items[0].id).toBe('slot.assignRunningAgent')
    expect(items[1].id).toBe('agent.kill')
  })
})

// ui-rules R34: red is for what removes something for good. A slot menu holds nothing of the kind: a stopped agent can be started again.
describe('the red items of the slot menus', () => {
  type Item = ReturnType<typeof buildSlotMenu>[number]
  const red = (items: Item[]): string[] => items.flatMap(i => [...(i.danger ? [i.id] : []), ...red(i.children ?? [])])

  it('none: "Stop agent" removes nothing', () => {
    const types = ['agent', 'empty', 'agent_list', 'usage', 'reference_graph', 'settings', 'library', 'agent_presets'] as const
    expect(Object.fromEntries(types.map(type => [type, red(buildSlotMenu(type))]))).toEqual({
      agent: [],
      empty: [],
      agent_list: [],
      usage: [],
      reference_graph: [],
      settings: [],
      library: [],
      agent_presets: [],
    })
  })
})

// ADR-0373: titles are resolved when the menu or the list is built — a switch shows the new language with the same items.
describe('language switch — slot menu and list() titles', () => {
  afterEach(() => {
    setLanguage('en')
  })

  type Shape = { id: string; title: string; children?: Shape[] }
  const shape = (items: ReturnType<typeof buildSlotMenu>): Shape[] =>
    items.map(i => ({ id: i.id, title: i.title, ...(i.children ? { children: shape(i.children) } : {}) }))

  it('the empty-slot menu: same ids in the same order, titles in the current language', () => {
    const before = shape(buildSlotMenu('empty'))
    setLanguage('ko')
    const after = shape(buildSlotMenu('empty'))

    type Ids = [string, Ids[] | undefined]
    const ids = (s: Shape[]): Ids[] => s.map(i => [i.id, i.children && ids(i.children)])
    expect(ids(after)).toEqual(ids(before))
    const container = before.find(i => i.id === 'container:slot.newContent')!
    expect(container.title).toBe('New content')
    expect(container.children!.map(c => c.title)).toEqual(['Open agent tree', 'Open usage limits', 'Open reference graph', 'Library'])
    expect(container.children![3].children!.map(c => c.title)).toEqual(['Library 1', 'Library 2', 'Library 3', 'Library 4'])
    expect(before.find(i => i.id === 'slot.split.topBottom')!.title).toBe('Split horizontally')
    const afterContainer = after.find(i => i.id === 'container:slot.newContent')!
    expect(afterContainer.title).toBe('새 콘텐츠') // hangul-ok
    expect(afterContainer.children![3].title).toBe('라이브러리') // hangul-ok
    expect(afterContainer.children![3].children![1].title).toBe('라이브러리 2') // hangul-ok
  })

  it('list() returns titles in the current language', () => {
    const title = (id: string) => list().find(c => c.id === id)?.title
    expect(title('slot.close')).toBe('Close')
    expect(title('slot.split.leftRight')).toBe('Split vertically')
    setLanguage('ko')
    expect(title('slot.close')).toBe('닫기') // hangul-ok
  })
})

/** Slot `s1` with a clean panel whose text field has the focus. */
function cleanPanelWithFocus() {
  const frame = document.createElement('div')
  frame.className = 'engram-slot-frame'
  frame.dataset.slotId = S1
  const field = document.createElement('input')
  frame.append(field)
  document.body.append(frame)
  field.focus()
  const unregister = registerPanel(S1, {
    commit: () => {},
    hasPendingEdits: () => false,
    inFlight: () => [],
  })
  return {
    field,
    remove: () => {
      unregister()
      frame.remove()
    },
  }
}

describe('a person\'s slot command that in the end leaves the panel there keeps the focus in its field', () => {
  let panel: ReturnType<typeof cleanPanelWithFocus>
  beforeEach(() => {
    panel = cleanPanelWithFocus()
  })
  afterEach(() => panel.remove())

  it.each([1, 2, 3, 4])('slot.fill.library%i — that library is open elsewhere and only shown there', async number => {
    libraryMock.runLibraryScreenCommand.mockResolvedValueOnce({ reused: true })
    await runAsHuman(`slot.fill.library${number}`, CTX)
    expect(libraryMock.runLibraryScreenCommand).toHaveBeenCalledTimes(1)
    expect(document.activeElement).toBe(panel.field)
  })

  it('slot.createAgentHere — the folder picker is cancelled', async () => {
    await runAsHuman('slot.createAgentHere', CTX)
    expect(pickMock.pickFolder).toHaveBeenCalledTimes(1)
    expect(document.activeElement).toBe(panel.field)
  })

  it.each([
    ['slot.close', vs.closeSlot],
    ['slot.empty', vs.setSlotContent],
    ['slot.popout', vs.moveSlotToWindow],
    ['slot.fill.agentList', vs.setSlotContent],
    ['slot.fill.usage', vs.setSlotContent],
    ['slot.fill.referenceGraph', vs.setSlotContent],
    ['slot.fill.library1', libraryMock.runLibraryScreenCommand],
  ])('%s — the shell refuses', async (id, spy) => {
    spy.mockRejectedValueOnce(new Error('refused (test)'))
    await expect(runAsHuman(id, CTX)).rejects.toThrow('refused (test)')
    expect(document.activeElement).toBe(panel.field)
  })
})

// ADR-0512: a command that removes or replaces a slot's panel is an in-page leave — a person's run asks about that slot; an agent's never does.
describe('slot commands that take a panel away, and the leave seam', () => {
  const dirty = {
    commit: () => {},
    hasPendingEdits: () => true,
    inFlight: () => [],
  }
  let unregister: () => void = () => {}
  beforeEach(() => {
    unregister = registerPanel(S1, dirty)
  })
  afterEach(() => {
    askedLeave()?.settle(false)
    unregister()
  })

  const cases = [
    ['slot.close', () => vs.closeSlot],
    ['slot.empty', () => vs.setSlotContent],
    ['slot.popout', () => vs.moveSlotToWindow],
  ] as const

  // T-283: no menu offers these on a settings slot, but a person's own key row can.
  const fills = [
    ['slot.fill.agentList', () => vs.setSlotContent, [V1, S1, { type: 'agent_list' }]],
    ['slot.fill.usage', () => vs.setSlotContent, [V1, S1, { type: 'usage', show_claude: true, show_codex: true }]],
    ['slot.fill.referenceGraph', () => vs.setSlotContent, [V1, S1, { type: 'reference_graph' }]],
    ...[1, 2, 3, 4].map(
      number =>
        [
          `slot.fill.library${number}`,
          () => libraryMock.runLibraryScreenCommand,
          ['libraryView.open', { number, view_id: V1, slot_id: S1 }],
        ] as const,
    ),
    ['slot.createAgentHere', () => pickMock.pickFolder, ['Select agent working directory']],
  ] as const

  it.each(fills)('%s by a person asks about its slot first: Cancel does nothing, going on runs it there', async (id, spy, sent) => {
    const cancelled = runAsHuman(id, CTX) as Promise<unknown>
    await vi.waitFor(() => expect(askedLeave()?.entries.map(entry => entry.slotId)).toEqual([S1]))
    askedLeave()!.settle(false)
    await expect(cancelled).resolves.toBeUndefined()
    expect(spy()).not.toHaveBeenCalled()

    const going = runAsHuman(id, CTX) as Promise<unknown>
    await vi.waitFor(() => expect(askedLeave()).not.toBeNull())
    askedLeave()!.settle(true)
    await going
    expect(spy()).toHaveBeenCalledTimes(1)
    expect(spy()).toHaveBeenCalledWith(...sent)
  })

  it.each(fills)('%s by an agent or the bus (run) asks nothing', async (id, spy) => {
    await run(id, CTX)
    expect(spy()).toHaveBeenCalled()
    expect(askedLeave()).toBeNull()
  })

  it.each(cases)('%s by a person asks about its slot first; Cancel leaves the slot as it is', async (id, spy) => {
    const result = runAsHuman(id, CTX) as Promise<unknown>
    await vi.waitFor(() => expect(askedLeave()?.entries.map(entry => entry.slotId)).toEqual([S1]))
    expect(spy()).not.toHaveBeenCalled()
    askedLeave()!.settle(false)
    await expect(result).resolves.toBeUndefined()
    expect(spy()).not.toHaveBeenCalled()
  })

  it('a key row that spells the slot id in another way: the same slot is asked about, and closed', async () => {
    unregister()
    const id = '0f8fad5b-d9cb-469f-a165-70867728950e'
    unregister = registerPanel(id, dirty)
    const result = runAsHuman('slot.close', { viewId: V1, slotId: id.toUpperCase() }) as Promise<unknown>
    await vi.waitFor(() => expect(askedLeave()?.entries.map(entry => entry.slotId)).toEqual([id]))
    askedLeave()!.settle(true)
    await result
    expect(vs.closeSlot).toHaveBeenCalledWith(V1, id)
  })

  it.each(cases)('%s by a person runs on the same slot once the leave goes on', async (id, spy) => {
    const result = runAsHuman(id, CTX) as Promise<unknown>
    await vi.waitFor(() => expect(askedLeave()).not.toBeNull())
    askedLeave()!.settle(true)
    await result
    expect(spy()).toHaveBeenCalledWith(V1, S1, ...(id === 'slot.empty' ? [{ type: 'empty' }] : []))
  })

  it.each(cases)('%s by an agent or the bus (run) on a slot with pending edits runs at once, asking nothing', (id, spy) => {
    run(id, CTX)
    expect(spy()).toHaveBeenCalled()
    expect(askedLeave()).toBeNull()
  })
})

// T-395: a page command called with an argument it does not take refuses with `INVALID_ARGUMENT`, before it asks anyone for anything. A plain `Error` reads `INTERNAL` on the bus.

import { beforeEach, describe, expect, it, vi } from 'vitest'

const sent = vi.hoisted(() => vi.fn(async (..._args: unknown[]): Promise<unknown> => undefined))
vi.mock('@tauri-apps/api/core', () => ({ invoke: sent }))
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => vi.fn()) }))
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ label: 'main', close: vi.fn(async () => undefined) }) }))
vi.mock('../api/clientFactory', () => ({
  agentClient: new Proxy({}, { get: () => sent }),
  getAgentClient: vi.fn(),
}))

import './contributions'
import { registerPhoneLinkCommands } from './phoneLinkCommands'
import { CommandFailure, getCommand, run, runAsHuman, type CommandArgs } from './registry'

const UUID = '0f8fad5b-d9cb-469f-a165-70867728950e'
const AT = { viewId: UUID, slotId: UUID }

const BAD: [string, CommandArgs][] = [
  // On the bus.
  ['agentTree.select', { agent: 3 }],
  ['keybindings.list', { command: null }],
  ['referenceGraph.show', { agent: 'a', mode: 'zoom' }],
  ['referenceGraph.show', { mode: 'focus' }],
  ['referenceGraph.show', { agent: 'a', item: 'b' }],
  ['referenceGraph.show', { search: 1 }],
  ['referenceGraph.show', { fit: 'yes' }],
  ['referenceGraph.show', {}],
  ['slot.closeOrTab', { viewId: UUID }],
  ['slot.closeOrTab', { ...AT, viewId: 'main' }],
  ['slot.closeOrTab', { ...AT, slotId: '2' }],
  ['slot.empty', { viewId: UUID }],
  ['slot.empty', { ...AT, viewId: '1' }],
  ['slot.empty', { ...AT, slotId: 'left' }],
  ['slot.toggleExpand', {}],
  ['slot.toggleExpand', { ...AT, viewId: '1' }],
  ['slot.toggleExpand', { ...AT, slotId: 'left' }],
  ['tab.next', { window: ' ' }],
  ['tab.previous', { window: 2 }],
  ['tab.switchByIndex', { index: 0 }],
  ['tab.switchByIndex', { index: 1, window: '' }],
  // In the window only.
  ['agent.spawn', { cwd: 'C:/p', harness: 'claude', parent: UUID }],
  ['agent.spawn', { harness: 'claude' }],
  ['agent.spawn', { cwd: 'C:/p' }],
  ['agent.spawn', { cwd: 'C:/p', harness: 'claude', mode: 'Loud' }],
  ['agent.rename', { name: 'x' }],
  ['agent.cancelQueuedInput', { inputId: 'i' }],
  ['agent.cancelQueuedInput', { agentId: UUID }],
  ['agent.interrupt', {}],
  ['agent.spawnInto', { harness: 'claude' }],
  ['agent.spawnInto', { cwd: 'C:/p' }],
  ['agent.spawnInto', { cwd: 'C:/p', harness: 'claude', slot: 7 }],
  ['agentlist.createAgent', { outputFormat: 'Loud' }],
  ['chat.toolGroup.setExpanded', { slotId: 's', groupKey: 'x', expanded: true }],
  ['chat.toolGroup.setExpanded', { slotId: 's', groupKey: 'tool:1', expanded: 'yes' }],
  ['layout.setSlotContent', { slotId: 's', content: { type: 'empty' } }],
  ['layout.setSlotContent', { viewId: 'v', content: { type: 'empty' } }],
  ['layout.setSlotContent', { ...AT, content: { type: 'no-such' } }],
  ['layout.setSlotContent', { ...AT, content: { type: 'agent' } }],
  ['settings.open', { tab: 3 }],
  ['slot.focus', { ...AT, slotId: 'left' }],
  ['slot.fill.agentList', { ...AT, viewId: '1' }],
  ['usageSlot.toggleClaude', { ...AT, slotId: '2', content: { type: 'usage', show_claude: true, show_codex: true } }],
  ['slot.renderMode.set', { slotId: 's', mode: 'loud' }],
  ['slot.scrollToBottom', {}],
  ['tab.create', { name: '  ' }],
  ['tab.switch', {}],
  ['tab.rename', { name: 'x' }],
  ['tab.rename', { view: 'v' }],
  ['tab.rename', { view: 'v', name: ' ' }],
  ['usageSlot.refresh', { content: { type: 'agent' } }],
  ['usageSlot.refresh', { content: { type: 'usage', show_claude: 1 } }],
  ['usageSlot.refresh', { content: { type: 'usage', show_claude: true, show_codex: true }, vendor: 'x' }],
  ['window.close', { if_empty: 'yes' }],
  ['window.close', { if_empty: true }],
  // A person's only.
  ['peers.setAddress', {}],
  ['phones.setAccess', {}],
  ['phones.add', { id: 1 }],
]

registerPhoneLinkCommands()
BAD.push(['phoneLink.setPc', {}], ['phoneLink.setPc', { address: null }], ['phoneLink.setPc', { id: 1 }])

beforeEach(() => {
  sent.mockClear()
  vi.spyOn(console, 'warn').mockImplementation(() => {})
})

describe('an argument a command does not take', () => {
  it.each(BAD)('%s %j', async (id, args) => {
    const call = getCommand(id)?.humanOnly === undefined ? run : runAsHuman
    const failure = await (async () => call(id, args))().catch((e: unknown) => e)
    expect(failure).toBeInstanceOf(CommandFailure)
    expect(failure).toMatchObject({ code: 'INVALID_ARGUMENT', message: expect.stringContaining(id) })
    expect(sent).not.toHaveBeenCalled()
  })
})

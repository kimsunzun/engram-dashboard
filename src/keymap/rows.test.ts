// File rows judged by the frontend (ADR-0528) and the default rows entry (R2).

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async () => undefined) }))
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => vi.fn()) }))

import { __resetRegistryForTest, register } from '../commands/registry'
import {
  __resetDefaultKeybindingsForTest,
  defaultKeyRows,
  judgeUserRows,
  missingArguments,
  registerDefaultKeybindings,
  userRowsOf,
} from './rows'

describe('judgeUserRows', () => {
  beforeEach(() => {
    __resetRegistryForTest()
    register({ id: 'tab.next', title: () => 'n', run: () => {} })
    register({ id: 'tab.switch', title: () => 's', requires: ['view'], run: () => {} })
    register({ id: 'slot.close', title: () => 'c', requires: ['viewId', 'slotId'], run: () => {} })
    register({ id: 'bus.cmd', title: () => 'b', help: { summary: 's', effect: 'write', required: ['name'] }, run: () => {} })
    register({ id: 'peers.trust', title: () => 't', humanOnly: 'a person approves trust', run: () => {} })
    register({ id: 'keybindings.set', title: () => 'k', noKeyRows: 'takes structured arguments', run: () => {} })
  })

  it('reports a row naming a command that takes no key rows, with the reason', () => {
    const { rows, problems } = judgeUserRows([{ key: 'f1', command: 'keybindings.set' }])
    expect(rows).toEqual([])
    expect(problems.map(p => [p.index, p.reason])).toEqual([[0, 'not_bindable']])
    expect(problems[0].message).toContain('takes structured arguments')
  })

  it('applies good rows in canonical form (omitted area = global, area by its table spelling)', () => {
    const { rows, problems } = judgeUserRows([
      { key: 'Control+Tab', command: 'tab.next' },
      { key: 'ctrl+r', command: null, area: 'TERMINAL' },
      { key: 'f2', command: 'tab.switch', area: 'global', args: { view: 'V' } },
      { key: 'f3', command: 'slot.close', area: 'slot' },
    ])
    expect(problems).toEqual([])
    expect(rows.map(r => [r.key, r.area, r.command, r.user])).toEqual([
      ['ctrl+tab', 'global', 'tab.next', true],
      ['ctrl+r', 'terminal', null, true],
      ['f2', 'global', 'tab.switch', true],
      ['f3', 'slot', 'slot.close', true],
    ])
    expect(rows[1].order).toBeGreaterThan(rows[0].order)
  })

  it('reports each kind of unusable row with its file index, and keeps applying the rest', () => {
    const bad = [
      'not an object',
      { key: 'ctrl+k ctrl+s', command: 'tab.next' },
      { key: 'ctrl+k', command: 'tab.next', area: 'chat>textInput' },
      { key: 'ctrl+k', command: 'gone.id' },
      { key: 'ctrl+k', command: 'peers.trust' },
      { key: 'ctrl+k', command: 7 },
      { key: 'ctrl+k', command: 'tab.next', args: [1] },
      { key: 'ctrl+k', command: 'tab.switch' },
      { key: 'ctrl+k', command: 'bus.cmd' },
      { key: 'ctrl+j', command: 'tab.next' },
    ]
    const { rows, problems } = judgeUserRows(bad)
    expect(problems.map(p => [p.index, p.reason])).toEqual([
      [0, 'not_an_object'],
      [1, 'malformed_key'],
      [2, 'unknown_area'],
      [3, 'unknown_command'],
      [4, 'human_only'],
      [5, 'bad_command'],
      [6, 'bad_args'],
      [7, 'missing_arguments'],
      [8, 'missing_arguments'],
    ])
    expect(problems[1].message).toContain('not supported yet')
    expect(problems[7].message).toContain('view')
    expect(rows.map(r => r.key)).toEqual(['ctrl+j'])
  })

  it('quotes an unknown area, an unknown command and a malformed key cut and escaped, and keeps the row as stored', () => {
    const bad = [
      { key: 'f1', command: 'tab.next', area: { a: 'x'.repeat(1000), b: 1 } },
      { key: 'f1', command: 'tab.next', area: 'y'.repeat(1000) },
      { key: 'f1', command: `${'z'.repeat(1000)}\n` },
      { key: `ctrl+${'x'.repeat(1000)}`, command: 'tab.next' },
    ]
    const { problems } = judgeUserRows(bad)
    expect(problems.map(p => p.reason)).toEqual(['unknown_area', 'unknown_area', 'unknown_command', 'malformed_key'])
    expect(problems[0].message).toBe('unknown area an object with 2 keys')
    expect(problems[1].message).toBe(`unknown area "${'y'.repeat(64)}"… (1000 characters)`)
    expect(problems[2].message).toBe(`unknown command "${'z'.repeat(64)}"… (1001 characters)`)
    expect(problems[3].message).toContain(`malformed key "ctrl+${'x'.repeat(59)}"… (1005 characters)`)
    problems.forEach((p, i) => expect(p.row).toBe(bad[i]))
  })

  it('target names a key press can give are never missing (slotId, viewId, agentId, window)', () => {
    register({ id: 'needs.agent', title: () => 'x', requires: ['agentId', 'window'], run: () => {} })
    expect(missingArguments('slot.close', undefined)).toEqual([])
    expect(missingArguments('needs.agent', undefined)).toEqual([])
    expect(missingArguments('tab.switch', { view: 'v' })).toEqual([])
    expect(missingArguments('tab.switch', {})).toEqual(['view'])
    // Own keys only — every object inherits `toString`.
    register({ id: 'needs.toString', title: () => 'x', requires: ['toString'], run: () => {} })
    expect(missingArguments('needs.toString', {})).toEqual(['toString'])
  })

  it('userRowsOf judges a snapshot once', () => {
    const snap = { rev: 1, file: 'ok' as const, bindings: [{ key: 'x', command: 'gone' }] }
    expect(userRowsOf(snap)).toBe(userRowsOf(snap))
    expect(userRowsOf(null)).toEqual({ rows: [], problems: [] })
  })
})

describe('registerDefaultKeybindings', () => {
  afterEach(() => {
    __resetDefaultKeybindingsForTest()
    vi.restoreAllMocks()
  })

  it('canonicalizes keys and skips a malformed row with an error line', () => {
    __resetDefaultKeybindingsForTest()
    const error = vi.spyOn(console, 'error').mockImplementation(() => {})
    registerDefaultKeybindings([
      { key: 'Ctrl+Tab', area: 'global', command: 'tab.next' },
      { key: 'ctrl+k ctrl+s', area: 'global', command: 'tab.next' },
    ])
    expect(defaultKeyRows().map(r => r.key)).toEqual(['ctrl+tab'])
    expect(error).toHaveBeenCalledOnce()
  })
})

describe('every default row names a registered command', () => {
  it('after every owner module is loaded', async () => {
    __resetRegistryForTest()
    __resetDefaultKeybindingsForTest()
    vi.resetModules()
    // ADR-0064 §4: the manifest alone loads every owner module — the keymap's own rows (popup.close, rename.commit/cancel) and the
    //   owners' rows (tab.next, chat.send, agent.interrupt, referenceGraph.activateNode/focusNode) included.
    await import('../commands/contributions')
    const registry = await import('../commands/registry')
    const rows = await import('./rows')
    const defaults = rows.defaultKeyRows()
    expect(defaults.length).toBeGreaterThan(0)
    expect(defaults.some(r => r.key === 'ctrl+tab' && r.area === 'global' && r.command === 'tab.next')).toBe(true)
    expect(defaults.some(r => r.key === 'escape' && r.area === 'global' && r.command === 'popup.close')).toBe(true)
    for (const area of ['tabbar > textInput', 'agentlist > textInput']) {
      expect(defaults.some(r => r.key === 'enter' && r.area === area && r.command === 'rename.commit'), area).toBe(true)
      expect(defaults.some(r => r.key === 'escape' && r.area === area && r.command === 'rename.cancel'), area).toBe(true)
    }
    expect(defaults.some(r => r.key === 'enter' && r.area === 'referenceGraph' && r.command === 'referenceGraph.activateNode')).toBe(true)
    expect(defaults.some(r => r.key === 'space' && r.area === 'referenceGraph' && r.command === 'referenceGraph.focusNode')).toBe(true)
    expect(defaults.filter(r => r.area === 'libraryScreen' || r.area === 'presetEditor').map(r => [r.area, r.key, r.command])).toEqual(
      expect.arrayContaining([
        ['libraryScreen', 'f5', 'libraryScreen.refresh'],
        ['libraryScreen', 'f2', 'libraryScreen.rename'],
        ['libraryScreen', 'delete', 'libraryScreen.delete'],
        ['libraryScreen', 'shift+delete', 'libraryScreen.delete'],
        ['presetEditor', 'escape', 'presetEditor.closeCard'],
      ]),
    )
    const chatRows = defaults.filter(r => r.area === 'chat' || r.area === 'chat > textInput').map(r => [r.area, r.key, r.command])
    expect(chatRows.sort()).toEqual([
      ['chat > textInput', 'alt+enter', 'chat.send'],
      ['chat > textInput', 'ctrl+enter', 'chat.send'],
      ['chat > textInput', 'enter', 'chat.send'],
      ['chat > textInput', 'meta+enter', 'chat.send'],
      ['chat', 'escape', 'agent.interrupt'],
    ])
    for (const row of defaults) {
      if (row.command !== null) expect(registry.getCommand(row.command), row.command).toBeDefined()
    }
  })
})

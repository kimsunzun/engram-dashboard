// Row choice (ADR-0527 decision 4), target arguments (ADR-0505 decision 1) and the global Esc row over the open-popup registry (ADR-0530).

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { __resetRegistryForTest, register, run, type KeyContext } from '../commands/registry'
import { areaChain } from './areas'
import { KEYMAP_DEFAULT_ROWS, registerKeymapCommands } from './coreBindings'
import { registerOpenPopup } from './openPopups'
import { resolveKey, type Decision, type FocusedSlot } from './resolver'
import {
  __resetDefaultKeybindingsForTest,
  defaultKeyRows,
  indexRows,
  judgeUserRows,
  registerDefaultKeybindings,
  type KeyRow,
} from './rows'
import { provideWidgetHandler } from './widgetHandlers'

const noFocus: FocusedSlot = () => null
const cleanups: (() => void)[] = []

beforeEach(() => {
  __resetRegistryForTest()
  __resetDefaultKeybindingsForTest()
})

afterEach(() => {
  for (const c of cleanups.splice(0)) c()
  document.body.innerHTML = ''
  vi.restoreAllMocks()
})

function cmd(id: string, extra: Partial<Parameters<typeof register>[0]> = {}): void {
  register({ id, title: () => id, run: () => {}, ...extra })
}

function resolve(
  target: Element | null,
  candidates: string[],
  user: unknown[] = [],
  opts: { repeat?: boolean; focused?: FocusedSlot } = {},
): Decision {
  const index = indexRows([...defaultKeyRows(), ...judgeUserRows(user).rows])
  return resolveKey({ chain: areaChain(target), candidates, target, repeat: opts.repeat ?? false }, index, opts.focused ?? noFocus)
}

const ran = (d: Decision): string | null => (d.kind === 'run' ? d.command.id : null)

function layout(): void {
  document.body.innerHTML = `
    <div data-view-id="V1">
      <div class="engram-slot-frame" data-slot-id="S1" data-content-slot="1">
        <div id="chat" data-rich-live="1" data-agent-id="A1" tabindex="-1"><textarea id="chat-input"></textarea></div>
      </div>
      <div class="engram-slot-frame" data-slot-id="S2"><div data-agent-list="1"><div id="tree-row" tabindex="0"></div></div></div>
      <div class="engram-slot-frame" data-slot-id="S3" data-content-slot="1">
        <div id="summary"><button id="summary-btn"></button></div>
        <div id="popup" data-engram-overlay="1"><button id="popup-btn"></button></div>
      </div>
    </div>`
}
const q = (sel: string) => document.querySelector(sel) as Element

describe('resolveKey — row choice', () => {
  it('latest first: a later user row beats an earlier one and the default at the same (key, area)', () => {
    cmd('a')
    cmd('b')
    cmd('c')
    registerDefaultKeybindings([{ key: 'ctrl+k', area: 'global', command: 'a' }])
    expect(ran(resolve(document.body, ['ctrl+k']))).toBe('a')
    expect(ran(resolve(document.body, ['ctrl+k'], [{ key: 'ctrl+k', command: 'b' }]))).toBe('b')
    expect(
      ran(resolve(document.body, ['ctrl+k'], [{ key: 'ctrl+k', command: 'b' }, { key: 'Ctrl+K', command: 'c', area: 'GLOBAL' }])),
    ).toBe('c')
  })

  it('two default rows at the same (key, area): the later declared is tried first, the earlier one when its when is false', () => {
    let holds = true
    cmd('earlier')
    cmd('later', { when: () => holds })
    registerDefaultKeybindings([
      { key: 'f2', area: 'global', command: 'earlier' },
      { key: 'f2', area: 'global', command: 'later' },
    ])
    expect(ran(resolve(document.body, ['f2']))).toBe('later')
    holds = false
    expect(ran(resolve(document.body, ['f2']))).toBe('earlier')
  })

  it('an unbind row stops: outer areas are not reached and the key is not consumed', () => {
    layout()
    cmd('tab.next')
    registerDefaultKeybindings([{ key: 'ctrl+tab', area: 'global', command: 'tab.next' }])
    const d = resolve(q('#chat'), ['ctrl+tab'], [{ key: 'ctrl+tab', command: null, area: 'slot' }])
    expect(d.kind).toBe('unbound')
    expect(ran(resolve(q('#chat'), ['ctrl+tab']))).toBe('tab.next')
  })

  it('an unknown command row is skipped and the default for that key stays', () => {
    cmd('tab.next')
    registerDefaultKeybindings([{ key: 'ctrl+tab', area: 'global', command: 'tab.next' }])
    expect(ran(resolve(document.body, ['ctrl+tab'], [{ key: 'ctrl+tab', command: 'gone.command' }]))).toBe('tab.next')
    // The same skip in the resolver itself, for a row whose command left the registry after it was judged.
    const index = indexRows([{ key: 'ctrl+tab', area: 'global', command: 'gone.too', user: true, order: 9 }, ...defaultKeyRows()])
    expect(ran(resolveKey({ chain: areaChain(null), candidates: ['ctrl+tab'], target: null, repeat: false }, index, noFocus))).toBe('tab.next')
  })

  it('a row whose when is false (or throws) is skipped; the older row applies', () => {
    cmd('old')
    cmd('gated', { when: () => false })
    cmd('broken', {
      when: () => {
        throw new Error('boom')
      },
    })
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    registerDefaultKeybindings([{ key: 'f2', area: 'global', command: 'old' }])
    expect(ran(resolve(document.body, ['f2'], [{ key: 'f2', command: 'gated' }]))).toBe('old')
    expect(ran(resolve(document.body, ['f2'], [{ key: 'f2', command: 'broken' }]))).toBe('old')
  })

  it('nothing bound → none', () => {
    expect(resolve(document.body, ['ctrl+q']).kind).toBe('none')
  })

  it('deepest area wins: a chat row beats a global row', () => {
    layout()
    cmd('deep')
    cmd('outer')
    registerDefaultKeybindings([
      { key: 'f3', area: 'global', command: 'outer' },
      { key: 'f3', area: 'chat', command: 'deep' },
    ])
    expect(ran(resolve(q('#chat'), ['f3']))).toBe('deep')
    expect(ran(resolve(document.body, ['f3']))).toBe('outer')
  })

  it('owner > textInput above textInput above owner', () => {
    layout()
    cmd('send')
    cmd('ownerCmd')
    registerDefaultKeybindings([
      { key: 'enter', area: 'chat', command: 'ownerCmd' },
      { key: 'enter', area: 'textInput', command: null },
    ])
    expect(resolve(q('#chat-input'), ['enter']).kind).toBe('unbound')
    registerDefaultKeybindings([{ key: 'enter', area: 'chat > textInput', command: 'send' }])
    expect(ran(resolve(q('#chat-input'), ['enter']))).toBe('send')
    expect(ran(resolve(q('#chat'), ['enter']))).toBe('ownerCmd')
  })

  it('a user row naming a humanOnly command never runs; a default row may', () => {
    cmd('peers.trust', { humanOnly: 'a person approves trust changes' })
    cmd('fallback')
    registerDefaultKeybindings([{ key: 'enter', area: 'global', command: 'fallback' }])
    const userRow: KeyRow = { key: 'enter', area: 'global', command: 'peers.trust', user: true, order: 1e9 }
    const index = indexRows([...defaultKeyRows(), userRow])
    expect(ran(resolveKey({ chain: areaChain(null), candidates: ['enter'], target: null, repeat: false }, index, noFocus))).toBe('fallback')
    registerDefaultKeybindings([{ key: 'f9', area: 'global', command: 'peers.trust' }])
    expect(ran(resolve(document.body, ['f9']))).toBe('peers.trust')
  })

  it('the key context carries repeat, the matched area and its element', () => {
    layout()
    const seen: KeyContext[] = []
    cmd('probe', { when: ctx => (seen.push(ctx), true) })
    registerDefaultKeybindings([{ key: 'f4', area: 'chat', command: 'probe' }])
    expect(ran(resolve(q('#chat'), ['f4'], [], { repeat: true }))).toBe('probe')
    expect(seen[0]).toMatchObject({ key: 'f4', area: 'chat', repeat: true, target: q('#chat'), areaElement: q('#chat') })
  })
})

describe('resolveKey — target arguments', () => {
  it('fills slotId/viewId/agentId from the chain and lays the row args over them', () => {
    layout()
    cmd('probe')
    registerDefaultKeybindings([{ key: 'f6', area: 'global', command: 'probe', args: { slotId: 'override', extra: 1 } }])
    const d = resolve(q('#chat'), ['f6'])
    expect(d.kind === 'run' && d.ctx.args).toEqual({ slotId: 'override', viewId: 'V1', agentId: 'A1', extra: 1 })
  })

  it('with no slot target in the chain, the window focused slot fills slotId/viewId', () => {
    cmd('probe')
    registerDefaultKeybindings([{ key: 'f6', area: 'global', command: 'probe' }])
    const d = resolve(document.body, ['f6'], [], { focused: () => ({ viewId: 'VF', slotId: 'SF' }) })
    expect(d.kind === 'run' && d.ctx.args).toEqual({ viewId: 'VF', slotId: 'SF' })
  })

  it('placesContent in the agent tree takes the focused slot; another slot command takes the tree frame', () => {
    layout()
    cmd('places', { placesContent: true })
    cmd('plain')
    registerDefaultKeybindings([
      { key: 'f7', area: 'global', command: 'places' },
      { key: 'f8', area: 'global', command: 'plain' },
    ])
    const focused: FocusedSlot = () => ({ viewId: 'V1', slotId: 'S1' })
    const a = resolve(q('#tree-row'), ['f7'], [], { focused })
    expect(a.kind === 'run' && a.ctx.args).toEqual({ viewId: 'V1', slotId: 'S1' })
    const b = resolve(q('#tree-row'), ['f8'], [], { focused })
    expect(b.kind === 'run' && b.ctx.args).toEqual({ viewId: 'V1', slotId: 'S2' })
  })
})

describe('the global Esc row and the open-popup registry', () => {
  beforeEach(() => {
    registerKeymapCommands()
    registerDefaultKeybindings(KEYMAP_DEFAULT_ROWS)
  })

  function runIt(d: Decision): void {
    if (d.kind !== 'run') throw new Error(`expected a run, got ${d.kind}`)
    void d.command.run(d.ctx.args, { human: true, key: d.ctx })
  }

  it('is inert while no popup is open', () => {
    layout()
    expect(resolve(q('#summary-btn'), ['escape']).kind).toBe('none')
    expect(resolve(document.body, ['escape']).kind).toBe('none')
  })

  it('closes the topmost registered popup from its owner row or the body, with the key context', () => {
    layout()
    const first = vi.fn()
    const top = vi.fn()
    cleanups.push(registerOpenPopup(document.createElement('div'), first))
    cleanups.push(registerOpenPopup(q('#popup'), top))
    runIt(resolve(q('#summary-btn'), ['escape']))
    expect(top).toHaveBeenCalledTimes(1)
    expect(top.mock.calls[0][0]).toMatchObject({ key: 'escape', area: 'global', target: q('#summary-btn') })
    runIt(resolve(document.body, ['shift+escape']))
    expect(top).toHaveBeenCalledTimes(2)
    expect(first).not.toHaveBeenCalled()
  })

  it('a popup unregistered by its cleanup (unmounted without closing) is no longer reached', () => {
    layout()
    const close = vi.fn()
    const unregister = registerOpenPopup(q('#popup'), close)
    unregister()
    unregister()
    expect(resolve(document.body, ['escape']).kind).toBe('none')
  })

  it('inside a popup, its own popup row runs its widget handler first', () => {
    layout()
    const own = vi.fn()
    const registered = vi.fn()
    cleanups.push(provideWidgetHandler(q('#popup'), 'popup.close', own))
    cleanups.push(registerOpenPopup(q('#popup'), registered))
    const d = resolve(q('#popup-btn'), ['escape'])
    expect(d.kind === 'run' && d.row.area).toBe('popup')
    runIt(d)
    expect(own).toHaveBeenCalledTimes(1)
    expect(registered).not.toHaveBeenCalled()
  })

  it('a deeper Esc row wins before the global row', () => {
    layout()
    cmd('chat.deep')
    registerDefaultKeybindings([{ key: 'escape', area: 'chat', command: 'chat.deep' }])
    cleanups.push(registerOpenPopup(q('#popup'), vi.fn()))
    expect(ran(resolve(q('#chat'), ['escape']))).toBe('chat.deep')
  })

  it('a later user global Esc row runs while its when holds, and falls through to popup.close while it is false', () => {
    layout()
    let holds = true
    cmd('mine', { when: () => holds })
    const close = vi.fn()
    cleanups.push(registerOpenPopup(q('#popup'), close))
    const user = [{ key: 'escape', command: 'mine', area: 'global' }]
    expect(ran(resolve(document.body, ['escape'], user))).toBe('mine')
    holds = false
    expect(ran(resolve(document.body, ['escape'], user))).toBe('popup.close')
  })

  it('a user unbind of Esc in global stops both', () => {
    layout()
    cleanups.push(registerOpenPopup(q('#popup'), vi.fn()))
    expect(resolve(document.body, ['escape'], [{ key: 'escape', command: null }]).kind).toBe('unbound')
  })

  it('a target inside a popup without a handler does not fall back to the registered popup', () => {
    layout()
    cleanups.push(registerOpenPopup(document.createElement('div'), vi.fn()))
    expect(resolve(q('#popup-btn'), ['escape']).kind).toBe('none')
  })

  it('popup.close run without a key context (a click, __engramCmd) throws', () => {
    expect(() => run('popup.close')).toThrow(/runs only from a key/)
  })
})

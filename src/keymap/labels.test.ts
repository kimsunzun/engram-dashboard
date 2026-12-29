import { act, renderHook } from '@testing-library/react'
import { beforeEach, describe, expect, it } from 'vitest'

import { fakeKeybindingsClient, keybindingsSnapshot } from '../api/testing/fakeKeybindingsClient'
import { __resetRegistryForTest, register } from '../commands/registry'
import { areaChain } from './areas'
import { keyForCommand, keyLabel, useKeyLabels, type PlaceTarget } from './labels'
import { __resetDefaultKeybindingsForTest, defaultKeyRows, indexRows, judgeUserRows, registerDefaultKeybindings } from './rows'

describe('keyLabel', () => {
  it("VS Code's format, untranslated", () => {
    expect(keyLabel('ctrl+shift+y')).toBe('Ctrl+Shift+Y')
    expect(keyLabel('escape')).toBe('Esc')
    expect(keyLabel('shift+escape')).toBe('Shift+Esc')
    expect(keyLabel('up')).toBe('Up')
    expect(keyLabel('ctrl+pagedown')).toBe('Ctrl+PageDown')
    expect(keyLabel('f5')).toBe('F5')
    expect(keyLabel('shift+1')).toBe('Shift+1')
    expect(keyLabel('ctrl+=')).toBe('Ctrl+=')
  })
})

describe('keyForCommand', () => {
  beforeEach(() => {
    __resetRegistryForTest()
    __resetDefaultKeybindingsForTest()
    for (const id of ['send', 'tab.next', 'other']) register({ id, title: () => id, run: () => {} })
    document.body.innerHTML = '<div data-rich-live="1" id="chat"><textarea id="input"></textarea></div>'
  })

  function labelFor(id: string, target: Element | null, user: unknown[] = [], place?: PlaceTarget): string | null {
    const rows = [...defaultKeyRows(), ...judgeUserRows(user).rows]
    return keyForCommand(id, areaChain(target), rows, indexRows(rows), place)
  }

  it('among default rows in one area the first declared is shown', () => {
    registerDefaultKeybindings([
      { key: 'enter', area: 'chat > textInput', command: 'send' },
      { key: 'ctrl+enter', area: 'chat > textInput', command: 'send' },
    ])
    expect(labelFor('send', document.getElementById('input'))).toBe('enter')
  })

  it('a key a deeper row takes for another command is not shown; a user row is shown before defaults', () => {
    registerDefaultKeybindings([{ key: 'ctrl+tab', area: 'global', command: 'tab.next' }])
    expect(labelFor('tab.next', document.getElementById('chat'))).toBe('ctrl+tab')
    expect(labelFor('tab.next', document.getElementById('chat'), [{ key: 'ctrl+tab', command: 'other', area: 'chat' }])).toBeNull()
    expect(labelFor('tab.next', null, [{ key: 'ctrl+shift+y', command: 'tab.next' }])).toBe('ctrl+shift+y')
    expect(labelFor('tab.next', null, [{ key: 'ctrl+tab', command: null }])).toBeNull()
  })

  it('a key taken first by a command whose key is shown for this one is shown; without that word it is not', () => {
    register({ id: 'send.ownWay', title: () => 'own way', keyShownFor: 'send', run: () => {} })
    registerDefaultKeybindings([
      { key: 'ctrl+v', area: 'chat', command: 'send' },
      { key: 'ctrl+shift+v', area: 'chat', command: 'send' },
      { key: 'ctrl+v', area: 'chat', command: 'send.ownWay' },
    ])
    const chat = document.getElementById('chat')
    expect(labelFor('send', chat)).toBe('ctrl+v')
    expect(labelFor('send', chat, [{ key: 'ctrl+v', area: 'chat', command: null }])).toBe('ctrl+shift+v')
    expect(labelFor('send', chat, [{ key: 'ctrl+v', area: 'chat', command: 'other' }])).toBe('ctrl+shift+v')
  })

  it('deepest area first: a key of the place\'s own area is shown before an outer area\'s', () => {
    document.body.innerHTML = '<div class="engram-slot-frame" data-slot-id="s1"><div id="in-slot"></div></div>'
    registerDefaultKeybindings([
      { key: 'f1', area: 'global', command: 'tab.next' },
      { key: 'f2', area: 'slot', command: 'tab.next' },
    ])
    expect(labelFor('tab.next', document.getElementById('in-slot'))).toBe('f2')
    expect(labelFor('tab.next', null)).toBe('f1')
  })

  it('deepest area first also when the deeper row was declared first', () => {
    document.body.innerHTML = '<div class="engram-slot-frame" data-slot-id="s1"><div id="in-slot"></div></div>'
    registerDefaultKeybindings([
      { key: 'f2', area: 'slot', command: 'tab.next' },
      { key: 'f1', area: 'global', command: 'tab.next' },
    ])
    expect(labelFor('tab.next', document.getElementById('in-slot'))).toBe('f2')
  })

  it("a row's target args must name this place: equal is shown, another target is not, a left-out one only where the command's fallback is this place", () => {
    const fallsHere: PlaceTarget = { view: { value: 'v1', fallback: 'v1' } }
    const fallsElsewhere: PlaceTarget = { view: { value: 'v1', fallback: 'v2' } }
    expect(labelFor('tab.next', null, [{ key: 'f5', command: 'tab.next', args: { view: 'v1' } }], fallsElsewhere)).toBe('f5')
    expect(labelFor('tab.next', null, [{ key: 'f5', command: 'tab.next', args: { view: 'v2' } }], fallsHere)).toBeNull()
    expect(labelFor('tab.next', null, [{ key: 'f5', command: 'tab.next' }], fallsHere)).toBe('f5')
    expect(labelFor('tab.next', null, [{ key: 'f5', command: 'tab.next' }], fallsElsewhere)).toBeNull()
  })

  it('a target the chain fills counts as given; one left without a value hides the key only for a command that requires it', () => {
    register({ id: 'needsAgent', title: () => 'needs agent', requires: ['agentId'], run: () => {} })
    document.body.innerHTML = '<div data-rich-live="1" data-agent-id="a1" id="chat"></div>'
    const place: PlaceTarget = { agentId: { value: 'a1' } }
    const rows = [{ key: 'f8', command: 'needsAgent' }, { key: 'f9', command: 'tab.next' }]
    expect(labelFor('needsAgent', document.getElementById('chat'), rows, place)).toBe('f8')
    expect(labelFor('needsAgent', null, rows, place)).toBeNull()
    expect(labelFor('tab.next', null, rows, place)).toBe('f9')
    expect(labelFor('needsAgent', document.getElementById('chat'), rows, { agentId: { value: 'a2' } })).toBeNull()
  })

  it('a command that places content takes no slot target from a control slot (the agent tree); other slot commands do', () => {
    register({ id: 'fillHere', title: () => 'fill', requires: ['viewId', 'slotId'], placesContent: true, run: () => {} })
    register({ id: 'closeHere', title: () => 'close', requires: ['viewId', 'slotId'], run: () => {} })
    document.body.innerHTML =
      '<div data-view-id="v1"><div class="engram-slot-frame" data-slot-id="s1"><div data-agent-list="1" id="tree"></div></div>' +
      '<div class="engram-slot-frame" data-slot-id="s2" data-content-slot="1"><div id="content"></div></div></div>'
    const rows = [{ key: 'f10', command: 'fillHere' }, { key: 'f11', command: 'closeHere' }]
    const tree: PlaceTarget = { viewId: { value: 'v1' }, slotId: { value: 's1' } }
    expect(labelFor('fillHere', document.getElementById('tree'), rows, tree)).toBeNull()
    expect(labelFor('closeHere', document.getElementById('tree'), rows, tree)).toBe('f11')
    const content: PlaceTarget = { viewId: { value: 'v1' }, slotId: { value: 's2' } }
    expect(labelFor('fillHere', document.getElementById('content'), rows, content)).toBe('f10')
  })

  it('the row the key lands on decides: an older row for this target shadowed by a later one for another is not shown', () => {
    const user = [
      { key: 'f5', command: 'tab.next', args: { view: 'v1' } },
      { key: 'f5', command: 'tab.next', args: { view: 'v2' } },
    ]
    expect(labelFor('tab.next', null, user, { view: { value: 'v1' } })).toBeNull()
    expect(labelFor('tab.next', null, user, { view: { value: 'v2' } })).toBe('f5')
  })

  it('latest user row first within an area', () => {
    const user = [
      { key: 'f3', command: 'tab.next' },
      { key: 'f4', command: 'tab.next' },
    ]
    expect(labelFor('tab.next', null, user)).toBe('f4')
  })
})

describe('useKeyLabels — the live rows', () => {
  beforeEach(() => {
    __resetRegistryForTest()
    __resetDefaultKeybindingsForTest()
    register({ id: 'tab.next', title: () => 'next', run: () => {} })
    registerDefaultKeybindings([{ key: 'ctrl+tab', area: 'global', command: 'tab.next' }])
  })

  it('shows the default key as a label, then follows each newer snapshot: a rebind shows the new key, an unbind shows none', () => {
    const keys = fakeKeybindingsClient(null)
    const chain = areaChain(null)
    const { result } = renderHook(() => useKeyLabels(keys.client))
    expect(result.current('tab.next', chain)).toBe('Ctrl+Tab')
    act(() => keys.set(keybindingsSnapshot(1, [{ key: 'ctrl+shift+y', command: 'tab.next' }])))
    expect(result.current('tab.next', chain)).toBe('Ctrl+Shift+Y')
    act(() => keys.set(keybindingsSnapshot(2, [{ key: 'ctrl+tab', command: null }])))
    expect(result.current('tab.next', chain)).toBeNull()
  })

  it('a place not known yet shows nothing', () => {
    const { result } = renderHook(() => useKeyLabels(fakeKeybindingsClient(null).client))
    expect(result.current('tab.next', null)).toBeNull()
  })
})

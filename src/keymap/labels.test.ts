import { beforeEach, describe, expect, it } from 'vitest'

import { __resetRegistryForTest, register } from '../commands/registry'
import { areaChain } from './areas'
import { keyForCommand, keyLabel } from './labels'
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

  function labelFor(id: string, target: Element | null, user: unknown[] = []): string | null {
    const rows = [...defaultKeyRows(), ...judgeUserRows(user).rows]
    return keyForCommand(id, areaChain(target), rows, indexRows(rows))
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
})

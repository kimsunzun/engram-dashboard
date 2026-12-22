import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { FOCUS_SCOPE_ATTR, PRESET_EDITOR_SCOPE } from '../../commands/focusScope'
import { PRESET_EDITOR_COMMANDS } from '../../commands/keybindings'
import { __resetRegistryForTest, list, runAsHuman } from '../../commands/registry'
import { attachEditorKeys, registerPresetEditorCommands } from './presetEditorCommands'

beforeEach(() => {
  __resetRegistryForTest()
})

afterEach(() => {
  document.body.innerHTML = ''
})

function editorElement(): { root: HTMLElement; button: HTMLButtonElement } {
  const root = document.createElement('div')
  root.setAttribute(FOCUS_SCOPE_ATTR, PRESET_EDITOR_SCOPE)
  const button = document.createElement('button')
  root.appendChild(button)
  document.body.appendChild(root)
  return { root, button }
}

const handlers = () => ({ undo: vi.fn(), redo: vi.fn(), save: vi.fn(), closeCard: vi.fn() })

describe('the preset editor key commands', () => {
  it('registers closeCard, undo, redo and save once, not offered on the bus (no help)', () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    registerPresetEditorCommands()
    registerPresetEditorCommands()
    const ids = list().filter(c => c.id.startsWith('presetEditor.'))
    expect(ids.map(c => c.id)).toEqual(Object.values(PRESET_EDITOR_COMMANDS))
    expect(ids.every(c => c.help === undefined)).toBe(true)
    expect(warn).not.toHaveBeenCalled()
    warn.mockRestore()
  })

  it('each goes to the editor holding the focus — not another mounted editor — and a released editor takes none', () => {
    registerPresetEditorCommands()
    const one = editorElement()
    const two = editorElement()
    const first = handlers()
    const second = handlers()
    attachEditorKeys(one.root, first)
    const release = attachEditorKeys(two.root, second)
    two.button.focus()
    expect(runAsHuman(PRESET_EDITOR_COMMANDS.undo)).toBe(true)
    expect(runAsHuman(PRESET_EDITOR_COMMANDS.redo)).toBe(true)
    expect(runAsHuman(PRESET_EDITOR_COMMANDS.save)).toBe(true)
    expect(runAsHuman(PRESET_EDITOR_COMMANDS.closeCard)).toBe(true)
    expect([second.undo, second.redo, second.save, second.closeCard].map(f => f.mock.calls.length)).toEqual([1, 1, 1, 1])
    expect([first.undo, first.redo, first.save, first.closeCard].map(f => f.mock.calls.length)).toEqual([0, 0, 0, 0])
    release()
    expect(runAsHuman(PRESET_EDITOR_COMMANDS.save)).toBe(false)
  })

  it('with the focus in no editor they do nothing and return false', () => {
    registerPresetEditorCommands()
    const one = editorElement()
    const h = handlers()
    attachEditorKeys(one.root, h)
    expect(runAsHuman(PRESET_EDITOR_COMMANDS.undo)).toBe(false)
    expect(h.undo).not.toHaveBeenCalled()
  })
})

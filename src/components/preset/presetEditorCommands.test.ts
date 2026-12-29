import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

// The real client looks for the shell at import and warns on the real clock while it retries: a line too many in the counted ones below.
vi.mock('../../api/clientFactory', () => ({ agentClient: {} }))

import { fakeKeybindingsClient } from '../../api/testing/fakeKeybindingsClient'
import { FOCUS_SCOPE_ATTR, OWN_ESCAPE_ATTR, PRESET_EDITOR_SCOPE } from '../../commands/focusScope'
import { handleKeydown, installKeybindings } from '../../commands/keybindings'
import { __resetRegistryForTest, list, runAsHuman } from '../../commands/registry'
import { __resetDefaultKeybindingsForTest, registerDefaultKeybindings } from '../../keymap/rows'
import { attachEditorKeys, PRESET_EDITOR_COMMANDS, presetEditorKeyRows, registerPresetEditorCommands } from './presetEditorCommands'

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

// The editor's default rows in the keymap (area `presetEditor`), through the installed window listener.
describe('the preset editor keys', () => {
  let dispose: (() => void) | null = null
  const install = (mac = false, bindings: unknown[] = []) => {
    __resetDefaultKeybindingsForTest()
    registerDefaultKeybindings(presetEditorKeyRows(mac))
    dispose = installKeybindings(fakeKeybindingsClient({ rev: 1, file: 'ok', bindings }).client)
  }
  afterEach(() => {
    dispose?.()
    dispose = null
  })

  function press(target: EventTarget, init: KeyboardEventInit): KeyboardEvent {
    const e = new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...init })
    target.dispatchEvent(e)
    return e
  }

  function attached() {
    const { root, button } = editorElement()
    const keys = handlers()
    attachEditorKeys(root, keys)
    return { root, button, keys }
  }

  const WIN_KEYS: [string, KeyboardEventInit, keyof ReturnType<typeof handlers>][] = [
    ['Esc', { key: 'Escape' }, 'closeCard'],
    ['Ctrl+Z', { key: 'z', ctrlKey: true }, 'undo'],
    ['Ctrl+Shift+Z', { key: 'Z', ctrlKey: true, shiftKey: true }, 'redo'],
    ['Ctrl+Y', { key: 'y', ctrlKey: true }, 'redo'],
    ['Ctrl+S', { key: 's', ctrlKey: true }, 'save'],
  ]

  it.each(WIN_KEYS)('%s with the commands unregistered, focus in the editor → falls through', (_name, init) => {
    const { button } = attached()
    button.focus()
    install()
    expect(press(button, init).defaultPrevented).toBe(false)
  })

  it.each(WIN_KEYS)('%s with the focus outside the editor → falls through', (_name, init) => {
    registerPresetEditorCommands()
    const { keys } = attached()
    const outside = document.body.appendChild(document.createElement('button'))
    outside.focus()
    install()
    expect(press(outside, init).defaultPrevented).toBe(false)
    for (const spy of Object.values(keys)) expect(spy).not.toHaveBeenCalled()
  })

  it.each(WIN_KEYS)('%s with the focus in the editor → runs its command + preventDefault', (_name, init, act) => {
    registerPresetEditorCommands()
    const { button, keys } = attached()
    button.focus()
    install()
    expect(press(button, init).defaultPrevented).toBe(true)
    expect(keys[act]).toHaveBeenCalledTimes(1)
  })

  it('Esc with focus in the portal card (a second marked element) closes the card', () => {
    registerPresetEditorCommands()
    attached()
    const card = attached()
    card.button.focus()
    install()
    press(card.button, { key: 'Escape' })
    expect(card.keys.closeCard).toHaveBeenCalledTimes(1)
  })

  it.each(WIN_KEYS)('%s in a text field inside the editor falls through to the field', (_name, init) => {
    registerPresetEditorCommands()
    const { root, keys } = attached()
    const input = root.appendChild(document.createElement('input'))
    input.focus()
    install()
    expect(press(input, init).defaultPrevented).toBe(false)
    for (const spy of Object.values(keys)) expect(spy).not.toHaveBeenCalled()
  })

  it('Esc in a terminal inside the editor scope falls through to the terminal, also through its pre-key hook (PRD SD15)', () => {
    registerPresetEditorCommands()
    const { root, keys } = attached()
    const term = root.appendChild(document.createElement('div'))
    term.className = 'xterm'
    const helper = term.appendChild(document.createElement('div'))
    helper.tabIndex = 0
    helper.focus()
    install()
    expect(press(helper, { key: 'Escape' }).defaultPrevented).toBe(false)
    let taken = true
    helper.addEventListener('keydown', e => (taken = handleKeydown(e)))
    press(helper, { key: 'Escape' })
    expect(taken).toBe(false)
    expect(keys.closeCard).not.toHaveBeenCalled()
  })

  it('Esc inside an element that closes itself on Esc is left to that element, which still gets it', () => {
    registerPresetEditorCommands()
    const { root, keys } = attached()
    const form = root.appendChild(document.createElement('form'))
    form.setAttribute(OWN_ESCAPE_ATTR, '')
    const button = form.appendChild(document.createElement('button'))
    const own = vi.fn()
    form.addEventListener('keydown', own)
    button.focus()
    install()
    expect(press(button, { key: 'Escape' }).defaultPrevented).toBe(false)
    expect(own).toHaveBeenCalledTimes(1)
    expect(keys.closeCard).not.toHaveBeenCalled()
  })

  it('Mac: Cmd+Z · Cmd+Shift+Z · Cmd+S run undo · redo · save; Ctrl+Y is unbound', () => {
    registerPresetEditorCommands()
    const { button, keys } = attached()
    button.focus()
    install(true)
    press(button, { key: 'z', metaKey: true })
    press(button, { key: 'z', metaKey: true, shiftKey: true })
    press(button, { key: 's', metaKey: true })
    const ctrlY = press(button, { key: 'y', ctrlKey: true })
    expect([keys.undo, keys.redo, keys.save].map(f => f.mock.calls.length)).toEqual([1, 1, 1])
    expect(ctrlY.defaultPrevented).toBe(false)
  })

  it('a user row in the presetEditor area rebinds a key of the editor', () => {
    registerPresetEditorCommands()
    const { button, keys } = attached()
    button.focus()
    install(false, [{ key: 'f9', area: 'presetEditor', command: PRESET_EDITOR_COMMANDS.save }])
    expect(press(button, { key: 'F9' }).defaultPrevented).toBe(true)
    expect(keys.save).toHaveBeenCalledTimes(1)
  })
})

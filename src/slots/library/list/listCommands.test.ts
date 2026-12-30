import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const shell = vi.hoisted(() => ({ invoke: vi.fn(async (_cmd: string, _args?: unknown): Promise<unknown> => ({ moved: true })) }))
vi.mock('@tauri-apps/api/core', () => ({ invoke: (cmd: string, args?: unknown) => shell.invoke(cmd, args) }))

// The real client looks for the shell at import and warns on the real clock while it retries: a line too many in the counted ones below.
vi.mock('../../../api/clientFactory', () => ({ agentClient: {} }))

import { LIBRARY_SLOT_ATTR } from '../../../commands/focusScope'
import { fakeKeybindingsClient } from '../../../api/testing/fakeKeybindingsClient'
import { installKeybindings } from '../../../commands/keybindings'
import { __resetRegistryForTest, list, run, runAsHuman } from '../../../commands/registry'
import { __resetDefaultKeybindingsForTest, registerDefaultKeybindings } from '../../../keymap/rows'
import { attachListKeys, LIBRARY_COMMANDS, libraryKeyRows, registerListCommands } from './listCommands'

beforeEach(() => {
  __resetRegistryForTest()
  shell.invoke.mockClear()
})

afterEach(() => {
  document.body.innerHTML = ''
})

function focusInLibrary(number: number): void {
  const root = document.createElement('div')
  root.setAttribute(LIBRARY_SLOT_ATTR, String(number))
  const button = document.createElement('button')
  root.appendChild(button)
  document.body.appendChild(root)
  button.focus()
}

describe('the library key commands', () => {
  it('registers back, forward, refresh, find, rename and delete once — a second call keeps the first (no duplicate warning)', () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    registerListCommands()
    registerListCommands()
    expect(list().filter(c => c.id.startsWith('libraryScreen.')).map(c => c.id)).toEqual([
      LIBRARY_COMMANDS.back,
      LIBRARY_COMMANDS.forward,
      LIBRARY_COMMANDS.refresh,
      LIBRARY_COMMANDS.find,
      LIBRARY_COMMANDS.rename,
      LIBRARY_COMMANDS.delete,
    ])
    expect(warn).not.toHaveBeenCalled()
    warn.mockRestore()
  })

  it('they are not offered on the bus (no help) — the LLM uses libraryView.back / forward, library.rename and library.delete', () => {
    registerListCommands()
    for (const id of Object.values(LIBRARY_COMMANDS)) expect(list().find(c => c.id === id)?.help).toBeUndefined()
  })

  it('back / forward send libraryView.back / forward for the number holding the focus', async () => {
    registerListCommands()
    focusInLibrary(3)
    await expect(runAsHuman(LIBRARY_COMMANDS.back)).resolves.toBe(true)
    await runAsHuman(LIBRARY_COMMANDS.forward)
    expect(shell.invoke.mock.calls).toEqual([
      ['library_screen_command', { name: 'libraryView.back', args: { number: 3 } }],
      ['library_screen_command', { name: 'libraryView.forward', args: { number: 3 } }],
    ])
  })

  it('with the focus in no library slot they send nothing and resolve false', async () => {
    registerListCommands()
    await expect(runAsHuman(LIBRARY_COMMANDS.back)).resolves.toBe(false)
    expect(shell.invoke).not.toHaveBeenCalled()
  })

  it('refresh / find go to the list attached to the focused slot; another slot\'s list is not touched; a released list is not', () => {
    registerListCommands()
    const slot = (n: string) => {
      const root = document.createElement('div')
      root.setAttribute(LIBRARY_SLOT_ATTR, n)
      const button = document.createElement('button')
      root.appendChild(button)
      document.body.appendChild(root)
      return { root, button }
    }
    const one = slot('1')
    const two = slot('2')
    const listOne = { refresh: vi.fn(), find: vi.fn(), rename: vi.fn(() => true), delete: vi.fn(() => true) }
    const listTwo = { refresh: vi.fn(), find: vi.fn(), rename: vi.fn(() => true), delete: vi.fn(() => true) }
    attachListKeys(one.root, listOne)
    const release = attachListKeys(two.root, listTwo)
    two.button.focus()
    expect(runAsHuman(LIBRARY_COMMANDS.refresh)).toBe(true)
    expect(runAsHuman(LIBRARY_COMMANDS.find)).toBe(true)
    expect(listTwo.refresh).toHaveBeenCalledTimes(1)
    expect(listTwo.find).toHaveBeenCalledTimes(1)
    expect(listOne.refresh).not.toHaveBeenCalled()
    release()
    expect(runAsHuman(LIBRARY_COMMANDS.refresh)).toBe(false)
  })
})

describe('libraryScreen.delete by its caller', () => {
  const root = () => {
    focusInLibrary(2)
    return document.querySelector(`[${LIBRARY_SLOT_ATTR}]`)!
  }

  it("an agent's run brings up no question: it is refused, naming the command that deletes", () => {
    registerListCommands()
    const handlers = { refresh: vi.fn(), find: vi.fn(), rename: vi.fn(() => true), delete: vi.fn(() => true) }
    attachListKeys(root(), handlers)
    expect(() => run(LIBRARY_COMMANDS.delete, { number: 2, paths: ['m/a.md'] })).toThrow(/library\.delete \{paths\}/)
    expect(handlers.delete).not.toHaveBeenCalled()
    expect(runAsHuman(LIBRARY_COMMANDS.delete, { number: 2, paths: ['m/a.md'] })).toBe(true)
    expect(handlers.delete.mock.calls).toEqual([[['m/a.md']]])
  })

  it('null = not given: the list of the focused slot, its selection or its focused row', () => {
    registerListCommands()
    const handlers = { refresh: vi.fn(), find: vi.fn(), rename: vi.fn(() => true), delete: vi.fn(() => true) }
    attachListKeys(root(), handlers)
    expect(runAsHuman(LIBRARY_COMMANDS.delete, { number: null, paths: null })).toBe(true)
    expect(handlers.delete.mock.calls).toEqual([[undefined]])
    expect(runAsHuman(LIBRARY_COMMANDS.rename, { number: null, path: null })).toBe(true)
    expect(handlers.rename.mock.calls).toEqual([[undefined, true]])
  })

  it.each([{ number: '2' }, { paths: 'm/a.md' }, { paths: [1] }])('refuses arguments of another shape: %j', args => {
    registerListCommands()
    root()
    expect(() => runAsHuman(LIBRARY_COMMANDS.delete, args)).toThrow(/must be/)
  })
})

// The library's default rows in the keymap (area `libraryScreen`), through the installed window listener.
describe('the library keys', () => {
  let dispose: (() => void) | null = null
  const install = (mac = false) => {
    __resetDefaultKeybindingsForTest()
    registerDefaultKeybindings(libraryKeyRows(mac))
    dispose = installKeybindings(fakeKeybindingsClient().client)
  }
  beforeEach(() => {
    registerListCommands()
  })
  afterEach(() => {
    dispose?.()
    dispose = null
  })

  function press(target: EventTarget, init: KeyboardEventInit): KeyboardEvent {
    const e = new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...init })
    target.dispatchEvent(e)
    return e
  }

  /** A library slot with a list attached and the focus on its button; `steps` = the history commands sent. */
  function library() {
    focusInLibrary(2)
    const button = document.activeElement as HTMLButtonElement
    const root = button.parentElement as HTMLElement
    const list = { refresh: vi.fn(), find: vi.fn(), rename: vi.fn(() => true), delete: vi.fn(() => true) }
    attachListKeys(root, list)
    const steps = () => shell.invoke.mock.calls.map(([, args]) => (args as { name: string }).name)
    const field = () => {
      const input = root.appendChild(document.createElement('input'))
      input.focus()
      return input
    }
    return { button, list, steps, field }
  }

  function outsideButton(): HTMLButtonElement {
    const outside = document.body.appendChild(document.createElement('button'))
    outside.focus()
    return outside
  }

  it('Alt+← / Alt+→ with the focus in a library slot run back / forward and stop the webview history (preventDefault)', () => {
    const { button, steps } = library()
    install()
    expect(press(button, { key: 'ArrowLeft', altKey: true }).defaultPrevented).toBe(true)
    expect(press(button, { key: 'ArrowRight', altKey: true }).defaultPrevented).toBe(true)
    expect(steps()).toEqual(['libraryView.back', 'libraryView.forward'])
  })

  it('Alt+← with the focus outside every library slot falls through', () => {
    const { steps } = library()
    const outside = outsideButton()
    install()
    expect(press(outside, { key: 'ArrowLeft', altKey: true }).defaultPrevented).toBe(false)
    expect(steps()).toEqual([])
  })

  it('F5 / Ctrl+F with the focus in a library slot run refresh / find and stop the webview reload and find', () => {
    const { button, list } = library()
    install()
    expect(press(button, { key: 'F5' }).defaultPrevented).toBe(true)
    expect(press(button, { key: 'f', ctrlKey: true }).defaultPrevented).toBe(true)
    expect(list.refresh).toHaveBeenCalledTimes(1)
    expect(list.find).toHaveBeenCalledTimes(1)
  })

  it('F5 / Ctrl+F in a text field of a library slot are still taken; Alt+← there falls through to the field', () => {
    const { list, steps, field } = library()
    const input = field()
    install()
    expect(press(input, { key: 'F5' }).defaultPrevented).toBe(true)
    expect(press(input, { key: 'f', ctrlKey: true }).defaultPrevented).toBe(true)
    expect(press(input, { key: 'ArrowLeft', altKey: true }).defaultPrevented).toBe(false)
    expect(list.refresh).toHaveBeenCalledTimes(1)
    expect(list.find).toHaveBeenCalledTimes(1)
    expect(steps()).toEqual([])
  })

  it('F5 outside every library slot falls through (the webview reloads as before)', () => {
    const { list } = library()
    const outside = outsideButton()
    install()
    expect(press(outside, { key: 'F5' }).defaultPrevented).toBe(false)
    expect(list.refresh).not.toHaveBeenCalled()
  })

  it('F2 on the list renames its focused row, once while it is held; elsewhere in the slot, in a text field and outside it falls through', () => {
    const { button, list, field } = library()
    const rows = button.parentElement!.appendChild(document.createElement('div'))
    rows.setAttribute('data-library-list-body', '')
    rows.tabIndex = 0
    install()
    // The tree, the detail pane: the slot holds the focus, not the list.
    expect(press(button, { key: 'F2' }).defaultPrevented).toBe(false)
    expect(press(field(), { key: 'F2' }).defaultPrevented).toBe(false)
    const name = rows.appendChild(document.createElement('input'))
    name.focus()
    expect(press(name, { key: 'F2' }).defaultPrevented).toBe(false)
    expect(press(outsideButton(), { key: 'F2' }).defaultPrevented).toBe(false)
    expect(list.rename).not.toHaveBeenCalled()
    rows.focus()
    expect(press(rows, { key: 'F2' }).defaultPrevented).toBe(true)
    expect(press(rows, { key: 'F2', repeat: true }).defaultPrevented).toBe(true)
    expect(list.rename.mock.calls).toEqual([[undefined, true]])
  })

  it('Del and Shift+Del on the list delete what is selected, once while held; on a button or field in it, elsewhere in the slot and outside it falls through', () => {
    const { button, list, field } = library()
    const rows = button.parentElement!.appendChild(document.createElement('div'))
    rows.setAttribute('data-library-list-body', '')
    rows.tabIndex = 0
    install()
    const inRows = rows.appendChild(document.createElement('button'))
    const name = rows.appendChild(document.createElement('input'))
    for (const el of [button, field(), inRows, name, outsideButton()]) {
      el.focus()
      expect(press(el, { key: 'Delete' }).defaultPrevented).toBe(false)
      expect(press(el, { key: 'Delete', shiftKey: true }).defaultPrevented).toBe(false)
    }
    expect(list.delete).not.toHaveBeenCalled()
    rows.focus()
    expect(press(rows, { key: 'Delete' }).defaultPrevented).toBe(true)
    expect(press(rows, { key: 'Delete', repeat: true }).defaultPrevented).toBe(true)
    expect(list.delete.mock.calls).toEqual([[undefined]])
    expect(press(rows, { key: 'Delete', shiftKey: true }).defaultPrevented).toBe(true)
    expect(press(rows, { key: 'Delete', ctrlKey: true }).defaultPrevented).toBe(false)
    expect(list.delete).toHaveBeenCalledTimes(2)
  })

  it('Mac: F2 and Del are not taken', () => {
    const { button, list } = library()
    button.setAttribute('data-library-list-body', '')
    install(true)
    for (const key of ['F2', 'Delete']) expect(press(button, { key }).defaultPrevented).toBe(false)
    expect(list.rename).not.toHaveBeenCalled()
    expect(list.delete).not.toHaveBeenCalled()
  })

  it('Mac: Cmd+R / Cmd+F run refresh / find; F5 does not', () => {
    const { button, list } = library()
    install(true)
    press(button, { key: 'r', metaKey: true })
    press(button, { key: 'f', metaKey: true })
    expect(press(button, { key: 'F5' }).defaultPrevented).toBe(false)
    expect(list.refresh).toHaveBeenCalledTimes(1)
    expect(list.find).toHaveBeenCalledTimes(1)
  })

  it('Mac: Cmd+[ / Cmd+] run back / forward; Alt+← does not', () => {
    const { button, steps } = library()
    install(true)
    press(button, { key: '[', code: 'BracketLeft', metaKey: true })
    press(button, { key: ']', code: 'BracketRight', metaKey: true })
    expect(press(button, { key: 'ArrowLeft', altKey: true }).defaultPrevented).toBe(false)
    expect(steps()).toEqual(['libraryView.back', 'libraryView.forward'])
  })
})

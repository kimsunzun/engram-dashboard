import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const shell = vi.hoisted(() => ({ invoke: vi.fn(async (_cmd: string, _args?: unknown): Promise<unknown> => ({ moved: true })) }))
vi.mock('@tauri-apps/api/core', () => ({ invoke: (cmd: string, args?: unknown) => shell.invoke(cmd, args) }))

import { LIBRARY_SLOT_ATTR } from '../../../commands/focusScope'
import { LIBRARY_COMMANDS } from '../../../commands/keybindings'
import { __resetRegistryForTest, list, runAsHuman } from '../../../commands/registry'
import { attachListKeys, registerListCommands } from './listCommands'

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
  it('registers back, forward, refresh and find once — a second call keeps the first (no duplicate warning)', () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    registerListCommands()
    registerListCommands()
    expect(list().filter(c => c.id.startsWith('libraryScreen.')).map(c => c.id)).toEqual([
      LIBRARY_COMMANDS.back,
      LIBRARY_COMMANDS.forward,
      LIBRARY_COMMANDS.refresh,
      LIBRARY_COMMANDS.find,
    ])
    expect(warn).not.toHaveBeenCalled()
    warn.mockRestore()
  })

  it('they are not offered on the bus (no help) — the LLM uses libraryView.back / forward', () => {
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
    const listOne = { refresh: vi.fn(), find: vi.fn() }
    const listTwo = { refresh: vi.fn(), find: vi.fn() }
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

import { beforeEach, describe, expect, it, vi } from 'vitest'

const invokeMock = vi.fn(async (_cmd: string, _args?: unknown): Promise<unknown> => ({}))
vi.mock('@tauri-apps/api/core', () => ({
  invoke: (cmd: string, args?: unknown) => invokeMock(cmd, args),
}))

import { BusCommandError } from '../../api/agentClient'
import { libraryActions } from './libraryActions'

const sent = () => invokeMock.mock.calls.map(([cmd, args]) => ({ cmd, args }))

beforeEach(() => {
  invokeMock.mockReset()
  invokeMock.mockResolvedValue({})
})

describe('libraryActions — each write is the shell command of its name, through the screen invoke', () => {
  it('navigate · select · setCollapse carry the number (setCollapse is shared by all four) and their arguments', async () => {
    const a = libraryActions(2)
    await a.navigate('team/skills')
    await a.navigate(null)
    await a.select(['team/a.md', 'team/b'], ['instruction', 'folder'])
    await a.setCollapse('detail.presets', true)
    expect(sent()).toEqual([
      { cmd: 'library_screen_command', args: { name: 'libraryView.navigate', args: { number: 2, folder: 'team/skills' } } },
      { cmd: 'library_screen_command', args: { name: 'libraryView.navigate', args: { number: 2, folder: null } } },
      {
        cmd: 'library_screen_command',
        args: { name: 'libraryView.select', args: { number: 2, paths: ['team/a.md', 'team/b'], kinds: ['instruction', 'folder'] } },
      },
      { cmd: 'library_screen_command', args: { name: 'libraryView.setCollapse', args: { id: 'detail.presets', open: true } } },
    ])
  })

  it("back · forward answer whether the shell moved", async () => {
    invokeMock.mockResolvedValueOnce({ moved: true, state: {} }).mockResolvedValueOnce({ moved: false, state: {} })
    const a = libraryActions(4)
    await expect(a.back()).resolves.toBe(true)
    await expect(a.forward()).resolves.toBe(false)
    expect(sent().map(s => s.args)).toEqual([
      { name: 'libraryView.back', args: { number: 4 } },
      { name: 'libraryView.forward', args: { number: 4 } },
    ])
  })

  it('setLayout sends only the fields given; a null sort column is the shell word none, an absent one is not sent', async () => {
    const a = libraryActions(1)
    await a.setLayout({ widths: [200, 300] })
    await a.setLayout({ sort_column: null, sort_descending: false })
    await a.setLayout({ sort_column: 'kind', filter: ['skill'], expanded: ['team'], show_builtin: false })
    expect(sent().map(s => s.args)).toEqual([
      { name: 'libraryView.setLayout', args: { number: 1, widths: [200, 300] } },
      { name: 'libraryView.setLayout', args: { number: 1, sort_column: 'none', sort_descending: false } },
      {
        name: 'libraryView.setLayout',
        args: { number: 1, sort_column: 'kind', filter: ['skill'], expanded: ['team'], show_builtin: false },
      },
    ])
  })

  it("a shell refusal rejects as a BusCommandError with the code's arguments", async () => {
    invokeMock.mockRejectedValueOnce({
      code: 'CONFLICT',
      message: 'the saved view state would pass its size cap',
      retry: 'never',
      args: { bytes: 600000, limit_bytes: 524288 },
    })
    const refused = await libraryActions(1).select(['m/a'], ['folder']).catch((e: unknown) => e)
    expect(refused).toBeInstanceOf(BusCommandError)
    expect((refused as BusCommandError).code).toBe('CONFLICT')
    expect((refused as BusCommandError).args).toEqual({ bytes: 600000, limit_bytes: 524288 })
  })

  it('an invoke that never reached the table (a plain string) rejects as an Error naming the command', async () => {
    invokeMock.mockRejectedValueOnce('state not managed')
    await expect(libraryActions(1).back()).rejects.toThrow('library_screen_command libraryView.back: state not managed')
  })
})

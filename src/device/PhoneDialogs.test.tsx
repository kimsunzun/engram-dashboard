import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const daemon = vi.hoisted(() => ({
  busCommand: vi.fn(async (_name: string, _args: unknown): Promise<unknown> => ({})),
  replaced: new Set<() => void>(),
}))
vi.mock('../api/clientFactory', () => ({
  agentClient: {
    busCommand: (name: string, args: unknown) => daemon.busCommand(name, args),
    onDaemonReplaced: (cb: () => void) => {
      daemon.replaced.add(cb)
      return () => daemon.replaced.delete(cb)
    },
    connectionState: 'connected',
    onConnectionStateChange: () => () => {},
    onLibraryChanged: () => () => {},
    onAgentListUpdated: () => () => {},
    onProfileListUpdated: () => () => {},
  },
}))
const shell = vi.hoisted(() => ({ invoke: vi.fn(async (_cmd: string, _args?: unknown): Promise<unknown> => undefined) }))
vi.mock('@tauri-apps/api/core', () => ({ invoke: (cmd: string, args?: unknown) => shell.invoke(cmd, args) }))
const showInGraph = vi.hoisted(() => vi.fn(async (_target: unknown): Promise<void> => undefined))
vi.mock('../commands/referenceGraphCommands', async importOriginal => ({
  ...(await importOriginal<typeof import('../commands/referenceGraphCommands')>()),
  showInReferenceGraph: (target: unknown) => showInGraph(target),
}))
globalThis.IntersectionObserver = class {
  observe() {}
  disconnect() {}
} as unknown as typeof IntersectionObserver

import { BusCommandError } from '../api/agentClient'
import type { HostFoldersOk } from '../api/hostFolders'
import { clearLibraryQueriesForTest } from '../slots/library/libraryQueries'
import { answerBack } from './backLayers'
import { closeBlockedLaunch, showBlockedLaunch, useBlockedLaunch } from './blockedLaunch'
import { closeFolderPicker, pickPcFolder, useFolderPicker } from './folderPicker'
import { PhoneDialogs } from './PhoneDialogs'

const row = (path: string, hidden = false) => ({ name: path.split('/').filter(Boolean).pop() ?? path, path, hidden })
const level = (path: string, parent: string | null, entries: HostFoldersOk['entries'], more: Partial<HostFoldersOk> = {}): HostFoldersOk => ({
  path,
  display: path,
  parent,
  entries,
  truncated: false,
  unspellable: 0,
  ...more,
})
const START = level('', null, [row('C:/Users/me'), row('C:/')])
const HOME = level('C:/Users/me', 'C:/Users', [row('C:/Users/me/.git', true), row('C:/Users/me/work')])
const WORK = level('C:/Users/me/work', 'C:/Users/me', [])

let levels: Record<string, HostFoldersOk | (() => Promise<HostFoldersOk>)>
const asked = () => daemon.busCommand.mock.calls.filter(([name]) => name === 'host.folders').map(([, args]) => (args as { path?: string }).path ?? null)
const settle = () => act(async () => {})
const pressFolder = async (path: string) => {
  fireEvent.click(document.querySelector(`[data-folder="${path}"]`) as HTMLElement)
  await settle()
}
const drawn = () => [...document.querySelectorAll<HTMLElement>('[data-folder]')].map(el => el.dataset.folder)
const field = () => screen.getByTestId('folder-picker-path') as HTMLInputElement
const select = () => screen.getByTestId('folder-picker-select')

beforeEach(() => {
  levels = { '': START, 'C:/Users/me': HOME, 'C:/Users/me/work': WORK }
  daemon.busCommand.mockReset()
  daemon.busCommand.mockImplementation(async (name, args) => {
    if (name !== 'host.folders') return new Promise(() => {})
    const found = levels[(args as { path?: string }).path ?? '']
    if (found === undefined) throw new BusCommandError({ code: 'NOT_FOUND', message: 'x', args: { reason: 'not_found' } })
    return typeof found === 'function' ? found() : found
  })
})
afterEach(() => {
  act(() => {
    closeFolderPicker()
    closeBlockedLaunch()
  })
  cleanup()
})

async function ask(): Promise<{ picked: Promise<string | null> }> {
  render(<PhoneDialogs />)
  let picked!: Promise<string | null>
  act(() => {
    picked = pickPcFolder('Select the working folder')
  })
  await settle()
  return { picked }
}

describe('the folder picker of a phone (ADR-0553)', () => {
  it('starts with the start list, opens the folder that is pressed and answers the open one as the PC spells it', async () => {
    const { picked } = await ask()
    expect(screen.getByRole('heading').textContent).toBe('Select the working folder')
    expect(drawn()).toEqual(['C:/Users/me', 'C:/'])
    // Nothing is open yet, so there is nothing to select and nothing above.
    expect(select().getAttribute('aria-disabled')).toBe('true')
    expect(document.querySelector('[data-folder-up]')).toBeNull()

    await pressFolder('C:/Users/me')
    await pressFolder('C:/Users/me/work')
    expect(asked()).toEqual([null, 'C:/Users/me', 'C:/Users/me/work'])
    fireEvent.click(select())
    await expect(picked).resolves.toBe('C:/Users/me/work')
    expect(screen.queryByTestId('folder-picker')).toBeNull()
  })

  it('goes up by the parent the PC named, and from a root to the start list', async () => {
    levels['C:/Users'] = level('C:/Users', null, [row('C:/Users/me')])
    await ask()
    await pressFolder('C:/Users/me')
    for (let i = 0; i < 2; i++) {
      fireEvent.click(document.querySelector('[data-folder-up]') as HTMLElement)
      await settle()
    }
    expect(asked()).toEqual([null, 'C:/Users/me', 'C:/Users', null])
  })

  it('keeps hidden folders out until they are asked for', async () => {
    await ask()
    await pressFolder('C:/Users/me')
    expect(drawn()).toEqual(['C:/Users/me/work'])
    fireEvent.click(screen.getByTestId('folder-picker-hidden'))
    expect(drawn()).toEqual(['C:/Users/me/.git', 'C:/Users/me/work'])
  })

  it('opens a typed path on Enter, and selects nothing while the typed one is not open', async () => {
    const { picked } = await ask()
    await pressFolder('C:/Users/me')
    fireEvent.change(field(), { target: { value: 'C:/Users/me/work' } })
    expect(select().getAttribute('aria-disabled')).toBe('true')
    fireEvent.keyDown(field(), { key: 'Enter' })
    await settle()
    expect(field().value).toBe('C:\\Users\\me\\work')
    fireEvent.click(select())
    await expect(picked).resolves.toBe('C:/Users/me/work')
  })

  it.each([
    ['NOT_FOUND', 'not_found', 'There is no such folder on the PC.'],
    ['TIMEOUT', 'timed_out', 'The folder did not answer. It may be on a network drive that is not connected.'],
    ['CONFLICT', 'still_waiting', 'The PC is still waiting for this drive to answer. Try again in a moment.'],
    ['CONFLICT', 'unreadable', 'The PC could not open this folder.'],
    ['INVALID_ARGUMENT', undefined, 'Type the full path of a folder, such as C:\\work.'],
  ])('%s %s is said, the level before stays, and it can be tried again', async (code, reason, line) => {
    let refuse = true
    levels['C:/'] = async () => {
      if (refuse) throw new BusCommandError({ code, message: 'text of the daemon', args: reason === undefined ? undefined : { reason } })
      return level('C:/', null, [row('C:/x')])
    }
    await ask()
    await pressFolder('C:/')
    const refused = screen.getByTestId('folder-picker-refused')
    expect(refused.textContent).toContain(line)
    expect(refused.querySelector('svg.lucide-octagon-alert')?.nextSibling?.textContent).toBe(line)
    expect(drawn()).toEqual(['C:/Users/me', 'C:/'])
    refuse = false
    fireEvent.click(screen.getByTestId('folder-picker-again'))
    await settle()
    expect(drawn()).toEqual(['C:/x'])
    expect(screen.queryByTestId('folder-picker-refused')).toBeNull()
  })

  it('an answer that comes after a newer request is dropped', async () => {
    let late!: (ok: HostFoldersOk) => void
    levels['C:/'] = () => new Promise(resolve => (late = resolve))
    await ask()
    await pressFolder('C:/')
    await pressFolder('C:/Users/me')
    await act(async () => late(level('C:/', null, [row('C:/x')])))
    expect(field().value).toBe('C:\\Users\\me')
  })

  it('a path typed while a folder opens stays when it is there; one typed before is replaced', async () => {
    let answer!: (ok: HostFoldersOk) => void
    levels['C:/'] = () => new Promise(resolve => (answer = resolve))
    await ask()
    fireEvent.change(field(), { target: { value: 'typed before' } })
    await pressFolder('C:/')
    fireEvent.change(field(), { target: { value: 'C:/Users/me' } })
    await act(async () => answer(level('C:/', null, [row('C:/x')])))
    expect(drawn()).toEqual(['C:/x'])
    expect(field().value).toBe('C:/Users/me')
    // The typed one is opened first, as ever.
    expect(select().getAttribute('aria-disabled')).toBe('true')

    await pressFolder('C:/x')
    levels['C:/x'] = level('C:/x', 'C:/', [])
    await pressFolder('C:/x')
    expect(field().value).toBe('C:\\x')
  })

  it('says after a second that it waits', async () => {
    levels['C:/'] = () => new Promise(() => {})
    await ask()
    vi.useFakeTimers()
    try {
      fireEvent.click(document.querySelector('[data-folder="C:/"]') as HTMLElement)
      act(() => void vi.advanceTimersByTime(999))
      expect(screen.queryByText('Waiting for the PC…')).toBeNull()
      act(() => void vi.advanceTimersByTime(1))
      expect(screen.getByText('Waiting for the PC…')).toBeTruthy()
    } finally {
      vi.useRealTimers()
    }
  })

  it('says what is not listed', async () => {
    levels['C:/'] = level('C:/', null, [row('C:/x')], { truncated: true, unspellable: 2 })
    await ask()
    await pressFolder('C:/')
    expect(screen.getByText('Only the first 1 folders are listed. Type the path of any other.')).toBeTruthy()
    expect(screen.getByText('Folders left out because their names cannot be shown: 2')).toBeTruthy()
  })

  it.each<[string, () => void]>([
    ['Cancel', () => fireEvent.click(screen.getByTestId('folder-picker-cancel'))],
    ['Esc', () => fireEvent.keyDown(screen.getByTestId('folder-picker-list'), { key: 'Escape' })],
  ])('%s answers no folder', async (_name, leave) => {
    const { picked } = await ask()
    leave()
    await expect(picked).resolves.toBeNull()
  })
})

describe('a refused start on a phone (ADR-0497, ADR-0551)', () => {
  const AGENT = 'bbbbbbbb-0000-4000-8000-000000000002'
  const reasons = [{ kind: 'broken', item: 'team/review.yaml', via: [], code: 'yaml-syntax', args: {}, line: 3 }]

  it('shows the reasons in a dialog until it is closed, and gives the focus back', async () => {
    const opener = document.body.appendChild(document.createElement('button'))
    try {
      opener.focus()
      render(<PhoneDialogs />)
      act(() => showBlockedLaunch(AGENT, reasons))
      await settle()
      expect(screen.getByRole('heading', { name: 'Launch blocked' })).toBeTruthy()
      expect(document.querySelector('[data-launch-blocked-reasons]')?.textContent).toBe('team/review.yaml (line 3): YAML syntax error')
      fireEvent.click(screen.getByTestId('blocked-launch-close'))
      await settle()
      expect(screen.queryByTestId('blocked-launch')).toBeNull()
      expect(document.activeElement).toBe(opener)
    } finally {
      opener.remove()
    }
  })

  describe('a press that shows its target behind the dialog', () => {
    const PRESET = 'team/review.yaml'
    const nothing = { presets: [], instructions: [], skills: [], hooks: [], settings: [], folders: [], conflicts: [], problems: [], notices: [] }
    const answers: Record<string, unknown> = {
      'agent.presets': { ...nothing, agent_id: AGENT, name: 'reviewer', default_preset: false, presets: [PRESET], cwd: 'D:/work', workspace_lock: null, harness: 'claude', mode: 'StreamJson', base_rev: 'r', takes_presets: true },
      'agent.launchBlocks': { agent_id: AGENT, name: 'reviewer', reasons: [] },
      'library.status': { daemon_id: 'd', mounts: [], config: '', suggested_new: '', root_generation: 1 },
      'preset.get': { ...nothing, path: PRESET, rev: 'r', agents: 1, instructions: [{ path: 'team/rules.md', line: 2 }, { path: 'team/codex.md', harness: 'codex', line: 3 }] },
    }
    const shown = () => screen.queryByTestId('blocked-launch') !== null
    const item = (name: string) => screen.getByRole('listitem', { name })
    const blocked = async () => {
      daemon.busCommand.mockImplementation(async name => answers[name] ?? new Promise(() => {}))
      render(<PhoneDialogs />)
      act(() => showBlockedLaunch(AGENT, reasons))
      await settle()
      await waitFor(() => item('review.yaml'))
      fireEvent.click(item('review.yaml'))
      await waitFor(() => item('rules.md'))
    }
    const failsOnce = async () => {
      throw new Error('refused')
    }
    beforeEach(() => {
      clearLibraryQueriesForTest()
      showInGraph.mockReset().mockImplementation(async () => undefined)
      shell.invoke.mockReset().mockImplementation(async () => undefined)
    })

    it.each<[string, () => void, () => void]>([
      ['[Graph]', () => fireEvent.click(screen.getByRole('button', { name: /Graph/ })), () => showInGraph.mockImplementationOnce(failsOnce)],
      [
        "an item's \"Show in reference graph\"",
        () => {
          fireEvent.contextMenu(item('rules.md'))
          fireEvent.click(document.querySelector('[data-preset-row-menu-item="show-in-graph"]')!)
        },
        () => showInGraph.mockImplementationOnce(failsOnce),
      ],
      [
        'going to an item',
        () => fireEvent.doubleClick(item('rules.md')),
        () => shell.invoke.mockImplementation(async cmd => (cmd === 'library_screen_command' ? failsOnce() : undefined)),
      ],
    ])('%s closes it, but not when it failed', async (_what, press, fail) => {
      await blocked()
      fail()
      press()
      await settle()
      expect(shown()).toBe(true)
      expect(screen.getAllByRole('alert').some(line => line.textContent?.includes('refused'))).toBe(true)
      shell.invoke.mockImplementation(async () => undefined)
      press()
      await settle()
      expect(shown()).toBe(false)
    })

    // jsdom focuses and clicks what is inert too; a phone does not.
    describe('what is opened from it is in its overlay and not inert', () => {
      const expectUsable = (el: Element | null) => {
        expect(el).not.toBeNull()
        expect(screen.getByTestId('blocked-launch').contains(el)).toBe(true)
        expect(el!.closest('[inert]')).toBeNull()
      }

      it("the row's menu; Back closes the menu first", async () => {
        await blocked()
        fireEvent.contextMenu(item('rules.md'))
        expectUsable(screen.getByRole('menu'))
        act(() => void answerBack())
        expect(screen.queryByRole('menu')).toBeNull()
        expect(shown()).toBe(true)
        act(() => void answerBack())
        expect(shown()).toBe(false)
      })

      it('the [Relink] popover, with the focus in its search; one Esc closes it, the next one the dialog', async () => {
        const gone = { kind: 'missing', item: PRESET, via: [], code: 'not-found', args: {} }
        daemon.busCommand.mockImplementation(
          async name => (name === 'agent.presets' ? { ...(answers[name] as object), problems: [gone] } : answers[name]) ?? new Promise(() => {}),
        )
        render(<PhoneDialogs />)
        act(() => showBlockedLaunch(AGENT, reasons))
        fireEvent.click(await screen.findByRole('button', { name: 'Relink review.yaml' }))
        const search = screen.getByRole('searchbox')
        expectUsable(search)
        expect(document.activeElement).toBe(search)
        fireEvent.keyDown(search, { key: 'Escape' })
        expect(screen.queryByRole('searchbox')).toBeNull()
        expect(shown()).toBe(true)
        expect(document.activeElement).toBe(item('review.yaml'))
        fireEvent.keyDown(document.activeElement!, { key: 'Escape' })
        expect(shown()).toBe(false)
      })

      it('the reason of a dimmed row', async () => {
        await blocked()
        fireEvent.mouseEnter(item('codex.md'))
        expectUsable(screen.getByRole('tooltip'))
      })
    })

    it('an answer that comes when the next refused start is shown leaves that one', async () => {
      await blocked()
      let answer!: () => void
      showInGraph.mockImplementationOnce(() => new Promise(resolve => (answer = resolve)))
      fireEvent.click(screen.getByRole('button', { name: /Graph/ }))
      act(() => showBlockedLaunch('another', reasons))
      await act(async () => answer())
      expect(useBlockedLaunch.getState().blocked?.agentId).toBe('another')
    })
  })

  describe('the focus after them', () => {
    const page: HTMLElement[] = []
    const button = () => {
      page.push(document.body.appendChild(document.createElement('button')))
      return page[page.length - 1]
    }
    afterEach(() => page.splice(0).forEach(el => el.remove()))
    const opens: [string, () => void, () => void][] = [
      ['the folder picker', () => void pickPcFolder('Folder'), closeFolderPicker],
      ['a refused start', () => showBlockedLaunch(AGENT, reasons), closeBlockedLaunch],
    ]

    it.each(opens)('%s: stays where the act of the answer put it', async (_what, open, close) => {
      const [opener, elsewhere] = [button(), button()]
      opener.focus()
      render(<PhoneDialogs />)
      act(open)
      await settle()
      act(() => {
        close()
        elsewhere.focus()
      })
      expect(document.activeElement).toBe(elsewhere)
    })

    it('one asked in place of another is the same opening: the focus goes back to before the first', async () => {
      const opener = button()
      opener.focus()
      render(<PhoneDialogs />)
      act(() => showBlockedLaunch(AGENT, reasons))
      await settle()
      expect(document.activeElement).not.toBe(opener)
      act(() => showBlockedLaunch('another', reasons))
      await settle()
      act(closeBlockedLaunch)
      expect(document.activeElement).toBe(opener)
    })
  })

  it('both dialogs close when the phone goes to another PC (ADR-0554)', async () => {
    const { picked } = await ask()
    act(() => showBlockedLaunch(AGENT, reasons))
    act(() => daemon.replaced.forEach(cb => cb()))
    await expect(picked).resolves.toBeNull()
    expect(useFolderPicker.getState().question).toBeNull()
    expect(useBlockedLaunch.getState().blocked).toBeNull()
  })
})

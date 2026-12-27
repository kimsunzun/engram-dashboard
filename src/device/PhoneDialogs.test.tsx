import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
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
globalThis.IntersectionObserver = class {
  observe() {}
  disconnect() {}
} as unknown as typeof IntersectionObserver

import { BusCommandError } from '../api/agentClient'
import type { HostFoldersOk } from '../api/hostFolders'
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
    expect(screen.getByTestId('folder-picker-refused').textContent).toContain(line)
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

  it('both dialogs close when the phone goes to another PC (ADR-0554)', async () => {
    const { picked } = await ask()
    act(() => showBlockedLaunch(AGENT, reasons))
    act(() => daemon.replaced.forEach(cb => cb()))
    await expect(picked).resolves.toBeNull()
    expect(useFolderPicker.getState().question).toBeNull()
    expect(useBlockedLaunch.getState().blocked).toBeNull()
  })
})

import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { LibraryViewNotice } from '../../../src-tauri/bindings/LibraryViewNotice'
import type { ViewStates } from '../../../src-tauri/bindings/ViewStates'

// ── The shell: view_states, the screen invoke, the focus report; and its notices ──
const shell = vi.hoisted(() => ({
  viewStates: null as unknown as () => Promise<unknown>,
  invoke: vi.fn(async (_cmd: string, _args?: unknown): Promise<unknown> => undefined),
  handlers: new Map<string, (e: { payload: unknown }) => void>(),
}))
vi.mock('@tauri-apps/api/core', () => ({
  invoke: (cmd: string, args?: unknown) => shell.invoke(cmd, args),
}))
vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(async (event: string, handler: (e: { payload: unknown }) => void) => {
    shell.handlers.set(event, handler)
    return () => shell.handlers.delete(event)
  }),
}))

// ── The daemon side: the bus reads and the re-fetch signals ──
const daemon = vi.hoisted(() => ({
  busCommand: vi.fn(async (_name: string, _args: unknown): Promise<unknown> => ({})),
  libraryChanged: new Set<() => void>(),
}))
vi.mock('../../api/clientFactory', () => ({
  agentClient: {
    busCommand: (name: string, args: unknown) => daemon.busCommand(name, args),
    connectionState: 'connected',
    onConnectionStateChange: () => () => {},
    onAgentListUpdated: () => () => {},
    onProfileListUpdated: () => () => {},
    onLibraryChanged: (cb: () => void) => {
      daemon.libraryChanged.add(cb)
      return () => daemon.libraryChanged.delete(cb)
    },
  },
}))

globalThis.IntersectionObserver = class {
  observe() {}
  disconnect() {}
} as unknown as typeof IntersectionObserver

import { clearLibraryQueriesForTest } from './libraryQueries'
import { resetLibraryViewStoreForTest } from './libraryViewStore'
import LibrarySlot from './LibrarySlot'

function notice(revision: number, folder: string | null, extra: Partial<LibraryViewNotice> = {}, widths: number[] = []): LibraryViewNotice {
  return {
    revision,
    number: 2,
    state: {
      folder,
      selection: [],
      selection_kinds: [],
      expanded: [],
      show_builtin: true,
      widths,
      sort_column: null,
      sort_descending: false,
      filter: [],
    },
    can_back: false,
    can_forward: false,
    ...extra,
  }
}

function viewStates(two: LibraryViewNotice): ViewStates {
  const blank = (number: number) => ({ ...notice(two.revision, null), number })
  return {
    revision: two.revision,
    libraries: [blank(1), two, blank(3), blank(4)],
    library_collapse: {},
    agent_presets: { working_folder: false, presets: false },
    selection: { revision: two.revision, libraries: [] },
  }
}

const screenCalls = () =>
  shell.invoke.mock.calls.filter(([cmd]) => cmd === 'library_screen_command').map(([, args]) => args)

async function mount(two: LibraryViewNotice) {
  shell.viewStates = async () => viewStates(two)
  render(<LibrarySlot slotId="slot-7" number={2} />)
  await screen.findByRole('region', { name: 'Details' })
}

beforeEach(() => {
  resetLibraryViewStoreForTest()
  shell.handlers.clear()
  shell.invoke.mockReset()
  shell.invoke.mockImplementation(async cmd => {
    if (cmd === 'view_states') return shell.viewStates()
    if (cmd === 'library_screen_command') return { moved: true, state: {} }
    return undefined
  })
  daemon.busCommand.mockReset()
  daemon.busCommand.mockImplementation(async name => (name === 'library.status' ? { mounts: [] } : {}))
  daemon.libraryChanged.clear()
})

afterEach(() => {
  cleanup()
  clearLibraryQueriesForTest()
})

describe('LibrarySlot — the frame of the library screen (ADR-0428)', () => {
  it("is a region named after its number, with the three panes as named regions and the detail's empty line", async () => {
    await mount(notice(3, null))
    expect(screen.getByRole('region', { name: 'Library 2' })).toBeTruthy()
    expect(screen.getByRole('region', { name: 'Folders' })).toBeTruthy()
    expect(screen.getByRole('region', { name: 'Items' })).toBeTruthy()
    expect(screen.getByRole('region', { name: 'Details' }).textContent).toBe('Select an item to see details.')
  })

  it("← and → follow the shell's history and send libraryView.back / forward for the number", async () => {
    await mount(notice(3, 'team', { can_back: true, can_forward: false }))
    const back = screen.getByRole('button', { name: 'Back' }) as HTMLButtonElement
    const forward = screen.getByRole('button', { name: 'Forward' }) as HTMLButtonElement
    expect(back.disabled).toBe(false)
    expect(forward.disabled).toBe(true)
    fireEvent.click(back)
    await waitFor(() => expect(screenCalls()).toEqual([{ name: 'libraryView.back', args: { number: 2 } }]))
  })

  it("the path shows the folder's parts; pressing one goes there, the title goes to the top", async () => {
    await mount(notice(3, 'team/skills'))
    const nav = screen.getByRole('navigation', { name: 'Location' })
    expect([...nav.querySelectorAll('button')].map(b => b.textContent)).toEqual(['Library 2', 'team', 'skills'])
    expect(screen.getByRole('button', { name: 'skills' }).getAttribute('aria-current')).toBe('location')
    fireEvent.click(screen.getByRole('button', { name: 'team' }))
    fireEvent.click(screen.getByRole('button', { name: 'Library 2' }))
    await waitFor(() =>
      expect(screenCalls()).toEqual([
        { name: 'libraryView.navigate', args: { number: 2, folder: 'team' } },
        { name: 'libraryView.navigate', args: { number: 2, folder: null } },
      ]),
    )
  })

  it("the shell's notice redraws it — nothing changes before it", async () => {
    await mount(notice(3, 'team'))
    fireEvent.click(screen.getByRole('button', { name: 'Library 2' }))
    expect(screen.getByRole('button', { name: 'team' })).toBeTruthy()
    act(() => shell.handlers.get('library-view:updated')!({ payload: notice(4, 'other', { can_forward: true }) }))
    expect(screen.queryByRole('button', { name: 'team' })).toBeNull()
    expect(screen.getByRole('button', { name: 'other' })).toBeTruthy()
    expect((screen.getByRole('button', { name: 'Forward' }) as HTMLButtonElement).disabled).toBe(false)
  })

  it('the panes take the saved widths; dragging a boundary resizes at once and writes the widths on release', async () => {
    await mount(notice(3, null, {}, [300, 200]))
    const tree = screen.getByRole('region', { name: 'Folders' })
    const detail = screen.getByRole('region', { name: 'Details' })
    expect(tree.style.width).toBe('300px')
    expect(detail.style.width).toBe('200px')
    const boundary = screen.getByRole('separator', { name: 'Resize the folder pane' })
    fireEvent.pointerDown(boundary, { clientX: 100, pointerId: 1 })
    fireEvent.pointerMove(boundary, { clientX: 150, pointerId: 1 })
    expect(tree.style.width).toBe('350px')
    fireEvent.pointerUp(boundary, { clientX: 150, pointerId: 1 })
    await waitFor(() =>
      expect(screenCalls()).toEqual([{ name: 'libraryView.setLayout', args: { number: 2, widths: [350, 200] } }]),
    )
    act(() => shell.handlers.get('library-view:updated')!({ payload: notice(5, null, {}, [350, 200]) }))
    expect(tree.style.width).toBe('350px')
  })

  it('the detail boundary grows the detail pane when dragged left, never below its minimum', async () => {
    await mount(notice(3, null, {}, [300, 200]))
    const detail = screen.getByRole('region', { name: 'Details' })
    const boundary = screen.getByRole('separator', { name: 'Resize the detail pane' })
    fireEvent.pointerDown(boundary, { clientX: 500, pointerId: 1 })
    fireEvent.pointerMove(boundary, { clientX: 450, pointerId: 1 })
    expect(detail.style.width).toBe('250px')
    fireEvent.pointerMove(boundary, { clientX: 900, pointerId: 1 })
    expect(detail.style.width).toBe('120px')
  })

  it('a pointer-down inside reports the slot focus for find-and-focus', async () => {
    await mount(notice(3, null))
    fireEvent.pointerDown(screen.getByRole('region', { name: 'Items' }))
    expect(shell.invoke).toHaveBeenCalledWith('slot_focus_report', expect.objectContaining({ slotId: 'slot-7' }))
  })

  it('reads library.status for the panes and reads it again when the library changes', async () => {
    await mount(notice(3, null))
    await waitFor(() => expect(daemon.busCommand.mock.calls.filter(([n]) => n === 'library.status')).toHaveLength(1))
    act(() => {
      for (const cb of daemon.libraryChanged) cb()
    })
    await waitFor(() => expect(daemon.busCommand.mock.calls.filter(([n]) => n === 'library.status')).toHaveLength(2))
  })

  it('a failed view state read shows its reason instead of the panes', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    shell.viewStates = async () => {
      throw new Error('layout lock poisoned')
    }
    render(<LibrarySlot slotId="slot-7" number={2} />)
    expect(await screen.findByText('The library view could not be read: Error: layout lock poisoned')).toBeTruthy()
    expect(screen.queryByRole('region', { name: 'Details' })).toBeNull()
  })
})

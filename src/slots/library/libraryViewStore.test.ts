import { act, renderHook } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { LibraryViewNotice } from '../../../src-tauri/bindings/LibraryViewNotice'
import type { LibraryViewState } from '../../../src-tauri/bindings/LibraryViewState'
import type { ViewStates } from '../../../src-tauri/bindings/ViewStates'
import {
  installLibraryViewStore,
  refreshLibraryViewStates,
  resetLibraryViewStoreForTest,
  readLibraryViewFresh,
  useLibraryCollapse,
  useLibrarySelection,
  useLibraryView,
  useLibraryViewReadError,
  type LibraryViewIpc,
} from './libraryViewStore'

const state = (folder: string | null, extra: Partial<LibraryViewState> = {}): LibraryViewState => ({
  folder,
  selection: [],
  selection_kinds: [],
  expanded: [],
  show_builtin: true,
  widths: [],
  sort_column: null,
  sort_descending: false,
  filter: [],
  ...extra,
})

const notice = (number: number, revision: number, folder: string | null, canBack = false): LibraryViewNotice => ({
  revision,
  number,
  state: state(folder),
  can_back: canBack,
  can_forward: false,
})

const read = (revision: number, folders: (string | null)[], collapse: Record<string, boolean> = {}): ViewStates => ({
  revision,
  libraries: folders.map((folder, i) => notice(i + 1, revision, folder)),
  library_collapse: collapse,
  agent_presets: { working_folder: false, presets: false },
  selection: { revision, libraries: [] },
})

function fakeIpc(answer: () => Promise<ViewStates>) {
  const log: string[] = []
  const handlers = new Map<string, (payload: unknown) => void>()
  const released: string[] = []
  const ipc: LibraryViewIpc = {
    listen: vi.fn(async (event: string, handler: (payload: unknown) => void) => {
      log.push(`listen ${event}`)
      handlers.set(event, handler)
      return () => released.push(event)
    }),
    invoke: async <T,>(cmd: string): Promise<T> => {
      log.push(`invoke ${cmd}`)
      return (await answer()) as T
    },
  }
  const emit = (event: string, payload: unknown) => act(() => handlers.get(event)!(payload))
  return { ipc, log, emit, released }
}

const views = () => renderHook(() => ({ one: useLibraryView(1), two: useLibraryView(2), collapse: useLibraryCollapse(), error: useLibraryViewReadError() }))

beforeEach(() => {
  resetLibraryViewStoreForTest()
})

afterEach(() => {
  vi.restoreAllMocks()
})

describe('libraryViewStore — the drawing copy of the shell view state (ADR-0428)', () => {
  it('listens to the three notices before it reads, and a read fills every number and the shared toggles', async () => {
    const f = fakeIpc(async () => read(5, ['team', null, null, null], { 'detail.presets': true }))
    const h = views()
    expect(h.result.current.one).toBeNull()
    await act(async () => {
      expect(await installLibraryViewStore(f.ipc)).toBe(true)
      await refreshLibraryViewStates(f.ipc)
    })
    expect(f.log).toEqual([
      'listen library-view:updated',
      'listen library-views:collapse',
      'listen library-views:selection',
      'invoke view_states',
    ])
    expect(h.result.current.one?.state.folder).toBe('team')
    expect(h.result.current.two?.state.folder).toBeNull()
    expect(h.result.current.collapse).toEqual({ 'detail.presets': true })
  })

  it('a notice not above the last applied for its number is dropped; each number is its own stream', async () => {
    const f = fakeIpc(async () => read(1, [null, null, null, null]))
    const h = views()
    await act(async () => {
      await installLibraryViewStore(f.ipc)
      await refreshLibraryViewStates(f.ipc)
    })
    f.emit('library-view:updated', notice(1, 7, 'a', true))
    f.emit('library-view:updated', notice(1, 6, 'late'))
    f.emit('library-view:updated', notice(1, 7, 'same revision'))
    f.emit('library-view:updated', notice(2, 3, 'b'))
    expect(h.result.current.one).toEqual({ state: state('a'), canBack: true, canForward: false })
    expect(h.result.current.two?.state.folder).toBe('b')
  })

  it('a read older than a notice already applied keeps the notice for that number and fills the others', async () => {
    let answer = read(1, [null, null, null, null])
    const f = fakeIpc(async () => answer)
    const h = views()
    await act(async () => {
      await installLibraryViewStore(f.ipc)
    })
    f.emit('library-view:updated', notice(1, 9, 'newer'))
    answer = read(8, ['older', 'from read', null, null])
    await act(async () => {
      await refreshLibraryViewStates(f.ipc)
    })
    expect(h.result.current.one?.state.folder).toBe('newer')
    expect(h.result.current.two?.state.folder).toBe('from read')
  })

  it('a collapse notice replaces the shared set; an older one is dropped', async () => {
    const f = fakeIpc(async () => read(2, [null, null, null, null], { library: false }))
    const h = views()
    await act(async () => {
      await installLibraryViewStore(f.ipc)
      await refreshLibraryViewStates(f.ipc)
    })
    f.emit('library-views:collapse', { revision: 4, collapse: { 'detail.agents': true } })
    f.emit('library-views:collapse', { revision: 3, collapse: { library: true } })
    expect(h.result.current.collapse).toEqual({ 'detail.agents': true })
  })

  it('a notice of another shape is dropped with a warning, not painted', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    const f = fakeIpc(async () => read(1, [null, null, null, null]))
    const h = views()
    await act(async () => {
      await installLibraryViewStore(f.ipc)
    })
    f.emit('library-view:updated', { number: 1, state: state('x') })
    expect(h.result.current.one).toBeNull()
    expect(warn).toHaveBeenCalledTimes(1)
  })

  it('a failed read is kept as the read error, returned to the caller, and cleared by the next good read', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    let fail = true
    const f = fakeIpc(async () => {
      if (fail) throw new Error('layout lock poisoned')
      return read(1, ['team', null, null, null])
    })
    const h = views()
    let failed: string | null = null
    await act(async () => {
      await installLibraryViewStore(f.ipc)
      failed = await refreshLibraryViewStates(f.ipc)
    })
    expect(h.result.current.error).toBe('Error: layout lock poisoned')
    expect(failed).toBe('Error: layout lock poisoned')
    fail = false
    await act(async () => {
      failed = await refreshLibraryViewStates(f.ipc)
    })
    expect(h.result.current.error).toBeNull()
    expect(failed).toBeNull()
    expect(h.result.current.one?.state.folder).toBe('team')
  })

  it('listens once per window — a second install registers nothing more', async () => {
    const f = fakeIpc(async () => read(1, [null, null, null, null]))
    await installLibraryViewStore(f.ipc)
    await installLibraryViewStore(f.ipc)
    expect(f.ipc.listen).toHaveBeenCalledTimes(3)
  })

  it('a failed listen releases what it registered, reports false, and the next install tries again', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    const f = fakeIpc(async () => read(1, [null, null, null, null]))
    const listen = f.ipc.listen as ReturnType<typeof vi.fn>
    const real = listen.getMockImplementation()!
    listen.mockImplementationOnce(real).mockImplementationOnce(async () => {
      throw new Error('no event plugin')
    })
    const h = views()
    let first: boolean | undefined
    await act(async () => {
      first = await installLibraryViewStore(f.ipc)
    })
    expect(first).toBe(false)
    expect(f.released).toEqual(['library-view:updated'])
    expect(h.result.current.error).toBe('Error: no event plugin')
    await expect(installLibraryViewStore(f.ipc)).resolves.toBe(true)
    expect(listen).toHaveBeenCalledTimes(5)
  })
})

describe('libraryViewStore — the selection summary the preset editor\'s ⇐ reads', () => {
  const row = (number: number, kinds: string[]) => ({ number, kinds, touched_at: null })

  it('a read fills the summary; a newer notice replaces it and an older one is dropped', async () => {
    const answer = { ...read(3, [null, null, null, null]), selection: { revision: 3, libraries: [row(1, ['skill'])] } }
    const f = fakeIpc(async () => answer)
    const h = renderHook(() => useLibrarySelection())
    expect(h.result.current).toBeNull()
    await act(async () => {
      await installLibraryViewStore(f.ipc)
      await refreshLibraryViewStates(f.ipc)
    })
    expect(h.result.current?.libraries).toEqual([row(1, ['skill'])])
    f.emit('library-views:selection', { revision: 5, libraries: [row(2, []), row(1, ['skill'])] })
    f.emit('library-views:selection', { revision: 4, libraries: [row(3, ['preset'])] })
    expect(h.result.current?.libraries).toEqual([row(2, []), row(1, ['skill'])])
  })

  it('a summary of another shape is dropped with a warning', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    const f = fakeIpc(async () => read(1, [null, null, null, null]))
    const h = renderHook(() => useLibrarySelection())
    await act(async () => {
      await installLibraryViewStore(f.ipc)
    })
    f.emit('library-views:selection', { revision: 2 })
    expect(h.result.current).toBeNull()
    expect(warn).toHaveBeenCalledTimes(1)
  })

  it('readLibraryViewFresh answers the number from its own read, though a newer notice is held, and applies the read', async () => {
    const f = fakeIpc(async () => read(1, ['team', 'docs', null, null]))
    const h = views()
    await act(async () => {
      await installLibraryViewStore(f.ipc)
    })
    f.emit('library-view:updated', notice(1, 2, 'newer'))
    let fresh: Awaited<ReturnType<typeof readLibraryViewFresh>> | undefined
    await act(async () => {
      fresh = await readLibraryViewFresh(1, f.ipc)
    })
    expect(fresh).toEqual({ view: { state: state('team'), canBack: false, canForward: false } })
    expect(h.result.current.one?.state.folder).toBe('newer')
    expect(h.result.current.two?.state.folder).toBe('docs')
  })

  it('readLibraryViewFresh answers null for a number its read holds none of, and the failure of a failed read', async () => {
    const f = fakeIpc(async () => ({ ...read(1, []), libraries: [] }))
    expect(await readLibraryViewFresh(3, f.ipc)).toEqual({ view: null })
    vi.spyOn(console, 'error').mockImplementation(() => {})
    const failing = fakeIpc(async () => Promise.reject(new Error('no shell')))
    expect(await readLibraryViewFresh(1, failing.ipc)).toEqual({ failed: 'Error: no shell' })
  })
})

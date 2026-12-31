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
  libraryChanged: new Set<{ cb: () => void }>(),
}))
vi.mock('../../api/clientFactory', () => ({
  agentClient: {
    busCommand: (name: string, args: unknown) => daemon.busCommand(name, args),
    connectionState: 'connected',
    onConnectionStateChange: () => () => {},
    onAgentListUpdated: () => () => {},
    onProfileListUpdated: () => () => {},
    // One entry per subscription, even of the same function — the count is what a test reads.
    onLibraryChanged: (cb: () => void) => {
      const entry = { cb }
      daemon.libraryChanged.add(entry)
      return () => daemon.libraryChanged.delete(entry)
    },
  },
}))

// The panes are P1–P3's; this file measures the frame and the props it hands them.
vi.mock('./tree/LibraryTreePane', () => ({
  default: ({ number, view }: { number: number; view: { folder: string | null } }) => (
    <p data-testid="tree-pane" data-number={number} data-folder={view.folder ?? ''} />
  ),
}))
vi.mock('./list/LibraryListPane', () => ({ default: () => <p data-testid="list-pane" data-library-list-body="" tabIndex={0} /> }))
vi.mock('./detail/LibraryDetailPane', () => ({ default: () => <p data-testid="detail-pane" /> }))
vi.mock('../../components/preset/PresetEditor', () => ({
  default: ({
    target,
    readOnly,
    lock,
  }: {
    target: { kind: 'preset'; path: string }
    readOnly?: boolean
    lock?: { locked: boolean; toggle: () => Promise<void>; release: (path: string) => void }
  }) => (
    <p data-testid="preset-editor" data-path={target.path} data-read-only={String(readOnly === true)} data-locked={String(lock?.locked)}>
      {lock ? (
        <>
          <button type="button" onClick={() => void lock.toggle()}>
            toggle lock
          </button>
          <button type="button" onClick={() => lock.release(target.path)}>
            preset gone
          </button>
        </>
      ) : null}
    </p>
  ),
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
      locked: null,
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

/** Makes the panes' row measure `width()` px wide; the returned spy restores it. */
function rowMeasuring(width: () => number) {
  return vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
    const w = this.hasAttribute('data-library-panes') ? width() : 0
    return { width: w, height: 0, top: 0, left: 0, right: w, bottom: 0, x: 0, y: 0, toJSON: () => ({}) } as DOMRect
  })
}

async function mount(two: LibraryViewNotice) {
  shell.viewStates = async () => viewStates(two)
  const rendered = render(<LibrarySlot slotId="slot-7" number={2} />)
  await screen.findByRole('region', { name: 'Details' })
  return rendered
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
  it('is a region named after its number, with the three panes in named regions, each handed the number and its view', async () => {
    await mount(notice(3, 'team'))
    expect(screen.getByRole('region', { name: 'Library 2' })).toBeTruthy()
    const tree = screen.getByRole('region', { name: 'Folders' }).querySelector('[data-testid="tree-pane"]')!
    expect(tree.getAttribute('data-number')).toBe('2')
    expect(tree.getAttribute('data-folder')).toBe('team')
    expect(screen.getByRole('region', { name: 'Items' }).querySelector('[data-testid="list-pane"]')).not.toBeNull()
    expect(screen.getByRole('region', { name: 'Details' }).querySelector('[data-testid="detail-pane"]')).not.toBeNull()
  })

  it("← and → follow the shell's history and send libraryView.back / forward for the number", async () => {
    await mount(notice(3, 'team', { can_back: true, can_forward: false }))
    const back = screen.getByRole('button', { name: 'Back' })
    const forward = screen.getByRole('button', { name: 'Forward' })
    expect(back.getAttribute('aria-disabled')).toBeNull()
    expect(forward.getAttribute('aria-disabled')).toBe('true')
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
    expect(screen.getByRole('button', { name: 'Forward' }).getAttribute('aria-disabled')).toBeNull()
  })

  it('the panes take the saved widths; dragging a boundary resizes at once and writes the widths on release', async () => {
    await mount(notice(3, null, {}, [300, 200]))
    const tree = screen.getByRole('region', { name: 'Folders' })
    const detail = screen.getByRole('region', { name: 'Details' })
    expect(tree.style.width).toBe('300px')
    expect(detail.style.width).toBe('200px')
    const boundary = screen.getByRole('separator', { name: 'Resize the folder pane' })
    fireEvent.pointerDown(boundary, { clientX: 100, pointerId: 1 })
    fireEvent.pointerMove(boundary, { clientX: 150, pointerId: 1, buttons: 1 })
    expect(tree.style.width).toBe('350px')
    expect(document.body.style.userSelect).toBe('none')
    fireEvent.pointerUp(boundary, { clientX: 150, pointerId: 1 })
    expect(document.body.style.userSelect).toBe('')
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
    fireEvent.pointerMove(boundary, { clientX: 450, pointerId: 1, buttons: 1 })
    expect(detail.style.width).toBe('250px')
    fireEvent.pointerMove(boundary, { clientX: 900, pointerId: 1, buttons: 1 })
    expect(detail.style.width).toBe('120px')
  })

  it.each([
    ['pointercancel', (b: HTMLElement) => fireEvent.pointerCancel(b, { pointerId: 1 })],
    ['window blur', () => fireEvent.blur(window)],
    ['a move with the button up', (b: HTMLElement) => fireEvent.pointerMove(b, { clientX: 180, pointerId: 1, buttons: 0 })],
  ])('a drag ended by %s goes back to the saved widths and writes nothing', async (_what, end) => {
    await mount(notice(3, null, {}, [300, 200]))
    const tree = screen.getByRole('region', { name: 'Folders' })
    const boundary = screen.getByRole('separator', { name: 'Resize the folder pane' })
    fireEvent.pointerDown(boundary, { clientX: 100, pointerId: 1 })
    fireEvent.pointerMove(boundary, { clientX: 160, pointerId: 1, buttons: 1 })
    expect(tree.style.width).toBe('360px')
    act(() => end(boundary))
    expect(tree.style.width).toBe('300px')
    expect(document.body.style.userSelect).toBe('')
    fireEvent.pointerUp(boundary, { clientX: 160, pointerId: 1 })
    expect(screenCalls()).toEqual([])
  })

  it('a release where the widths came back to the saved ones writes nothing; another button does not start a drag', async () => {
    await mount(notice(3, null, {}, [300, 200]))
    const tree = screen.getByRole('region', { name: 'Folders' })
    const boundary = screen.getByRole('separator', { name: 'Resize the folder pane' })
    fireEvent.pointerDown(boundary, { clientX: 100, pointerId: 1, button: 2 })
    fireEvent.pointerMove(boundary, { clientX: 150, pointerId: 1, buttons: 2 })
    expect(tree.style.width).toBe('300px')
    fireEvent.pointerUp(boundary, { clientX: 150, pointerId: 1, button: 2 })
    fireEvent.pointerDown(boundary, { clientX: 100, pointerId: 1 })
    fireEvent.pointerMove(boundary, { clientX: 150, pointerId: 1, buttons: 1 })
    fireEvent.pointerMove(boundary, { clientX: 100, pointerId: 1, buttons: 1 })
    fireEvent.pointerUp(boundary, { clientX: 100, pointerId: 1 })
    expect(tree.style.width).toBe('300px')
    expect(screenCalls()).toEqual([])
  })

  it('in a narrow slot the panes shrink to leave the list its minimum, without writing; a wider slot draws the saved widths again', async () => {
    let rowWidth = 500
    const rect = rowMeasuring(() => rowWidth)
    try {
      await mount(notice(3, null))
      const tree = screen.getByRole('region', { name: 'Folders' })
      const detail = screen.getByRole('region', { name: 'Details' })
      const shown = () => [parseInt(tree.style.width, 10), parseInt(detail.style.width, 10)]
      const [t500, d500] = shown()
      expect(500 - 8 - t500 - d500).toBeGreaterThanOrEqual(160)
      expect(t500).toBeLessThan(240)
      expect(d500).toBeLessThan(320)
      rowWidth = 1200
      act(() => {
        window.dispatchEvent(new Event('resize'))
      })
      expect(shown()).toEqual([240, 320])
      expect(screenCalls()).toEqual([])
    } finally {
      rect.mockRestore()
    }
  })

  // Saved [240, 320] in a 500 px row draw as [154, 177].
  it('in a narrow slot a drag that comes back to where it started writes nothing', async () => {
    const rect = rowMeasuring(() => 500)
    try {
      await mount(notice(3, null, {}, [240, 320]))
      const tree = screen.getByRole('region', { name: 'Folders' })
      expect(tree.style.width).toBe('154px')
      const boundary = screen.getByRole('separator', { name: 'Resize the folder pane' })
      fireEvent.pointerDown(boundary, { clientX: 100, pointerId: 1 })
      fireEvent.pointerMove(boundary, { clientX: 80, pointerId: 1, buttons: 1 })
      expect(tree.style.width).toBe('134px')
      fireEvent.pointerMove(boundary, { clientX: 100, pointerId: 1, buttons: 1 })
      fireEvent.pointerUp(boundary, { clientX: 100, pointerId: 1 })
      expect(tree.style.width).toBe('154px')
      expect(screenCalls()).toEqual([])
    } finally {
      rect.mockRestore()
    }
  })

  it.each([
    ['folder', 'Resize the folder pane', 80, [134, 177]],
    ['detail', 'Resize the detail pane', 120, [154, 157]],
  ] as const)(
    "in a narrow slot a drag of the %s pane writes the widths it draws — the other pane's drawn one, not its saved one — and they draw again as let go, also on a reload",
    async (_pane, name, toX, widths) => {
      const rect = rowMeasuring(() => 500)
      try {
        const { unmount } = await mount(notice(3, null, {}, [240, 320]))
        const boundary = screen.getByRole('separator', { name })
        fireEvent.pointerDown(boundary, { clientX: 100, pointerId: 1 })
        fireEvent.pointerMove(boundary, { clientX: toX, pointerId: 1, buttons: 1 })
        fireEvent.pointerUp(boundary, { clientX: toX, pointerId: 1 })
        await waitFor(() =>
          expect(screenCalls()).toEqual([{ name: 'libraryView.setLayout', args: { number: 2, widths: [...widths] } }]),
        )
        const drawn = () => [screen.getByRole('region', { name: 'Folders' }).style.width, screen.getByRole('region', { name: 'Details' }).style.width]
        const asLetGo = widths.map(w => `${w}px`)
        act(() => shell.handlers.get('library-view:updated')!({ payload: notice(5, null, {}, [...widths]) }))
        expect(drawn()).toEqual(asLetGo)
        unmount()
        resetLibraryViewStoreForTest()
        await mount(notice(5, null, {}, [...widths]))
        expect(drawn()).toEqual(asLetGo)
      } finally {
        rect.mockRestore()
      }
    },
  )

  // Saved [240, 320] in a 500.5 px row draw as [154, 177]; the folder pane's limit is 500.5 - 8 - 177 - 160 = 155.5.
  it('in a slot of a fractional width a drag to the limit writes the widths it draws, and the list keeps its minimum', async () => {
    const rect = rowMeasuring(() => 500.5)
    try {
      await mount(notice(3, null, {}, [240, 320]))
      const tree = screen.getByRole('region', { name: 'Folders' })
      const detail = screen.getByRole('region', { name: 'Details' })
      expect([tree.style.width, detail.style.width]).toEqual(['154px', '177px'])
      const boundary = screen.getByRole('separator', { name: 'Resize the folder pane' })
      fireEvent.pointerDown(boundary, { clientX: 100, pointerId: 1 })
      fireEvent.pointerMove(boundary, { clientX: 400, pointerId: 1, buttons: 1 })
      fireEvent.pointerUp(boundary, { clientX: 400, pointerId: 1 })
      await waitFor(() => expect(screenCalls()).toEqual([{ name: 'libraryView.setLayout', args: { number: 2, widths: [155, 177] } }]))
      act(() => shell.handlers.get('library-view:updated')!({ payload: notice(5, null, {}, [155, 177]) }))
      expect([tree.style.width, detail.style.width]).toEqual(['155px', '177px'])
      expect(500.5 - 8 - 155 - 177).toBeGreaterThanOrEqual(160)
    } finally {
      rect.mockRestore()
    }
  })

  // Saved [240, 320] in a 500 px row draw as [154, 177]; the list keeps 500 - 8 - widths ≥ 160 throughout.
  it('in a narrow slot a pane can be widened to a chosen width once another gave up room — each release draws as let go', async () => {
    const rect = rowMeasuring(() => 500)
    try {
      await mount(notice(3, null, {}, [240, 320]))
      const tree = screen.getByRole('region', { name: 'Folders' })
      const detail = screen.getByRole('region', { name: 'Details' })
      const release = async (name: string, fromX: number, toX: number, revision: number, widths: [number, number]) => {
        const boundary = screen.getByRole('separator', { name })
        fireEvent.pointerDown(boundary, { clientX: fromX, pointerId: 1 })
        fireEvent.pointerMove(boundary, { clientX: toX, pointerId: 1, buttons: 1 })
        fireEvent.pointerUp(boundary, { clientX: toX, pointerId: 1 })
        await waitFor(() => expect(screenCalls()[screenCalls().length - 1]).toEqual({ name: 'libraryView.setLayout', args: { number: 2, widths } }))
        act(() => shell.handlers.get('library-view:updated')!({ payload: notice(revision, null, {}, widths) }))
        expect([tree.style.width, detail.style.width]).toEqual(widths.map(w => `${w}px`))
      }
      // The detail pane gives up 47 px, then the folder pane takes 40 of them.
      await release('Resize the detail pane', 100, 147, 5, [154, 130])
      await release('Resize the folder pane', 100, 140, 7, [194, 130])
    } finally {
      rect.mockRestore()
    }
  })

  it.each([
    [350, 91],
    [200, 16],
  ])(
    'in a %i px slot, too narrow for the three minimums, the list keeps its minimum and the side panes share the rest (%i px each)',
    async (rowWidth, each) => {
      const rect = rowMeasuring(() => rowWidth)
      try {
        await mount(notice(3, null, {}, [240, 320]))
        const tree = screen.getByRole('region', { name: 'Folders' })
        const detail = screen.getByRole('region', { name: 'Details' })
        expect([tree.style.width, detail.style.width]).toEqual([`${each}px`, `${each}px`])
        expect(rowWidth - 8 - 2 * each).toBeGreaterThanOrEqual(160)
        // No room to give a pane drawn below its minimum: a drag moves nothing and writes nothing.
        const boundary = screen.getByRole('separator', { name: 'Resize the folder pane' })
        fireEvent.pointerDown(boundary, { clientX: 100, pointerId: 1 })
        fireEvent.pointerMove(boundary, { clientX: 160, pointerId: 1, buttons: 1 })
        expect(tree.style.width).toBe(`${each}px`)
        fireEvent.pointerUp(boundary, { clientX: 160, pointerId: 1 })
        expect(screenCalls()).toEqual([])
      } finally {
        rect.mockRestore()
      }
    },
  )

  it('each of the three pane frames says that its bar hides (ADR-0602)', async () => {
    const { container } = await mount(notice(3, null))
    const panes = [...container.querySelectorAll('[data-library-pane]')]
    expect(panes.map(pane => [pane.getAttribute('data-library-pane'), pane.classList.contains('engram-scrollbar-hides')])).toEqual([
      ['tree', true],
      ['list', true],
      ['detail', true],
    ])
  })

  it("the list region's classes: overflow-y-auto and overflow-x-hidden, not overflow-auto — sideways scrolling is the list body's", async () => {
    await mount(notice(3, null))
    const list = screen.getByRole('region', { name: 'Items' })
    expect(list.classList.contains('overflow-y-auto')).toBe(true)
    expect(list.classList.contains('overflow-x-hidden')).toBe(true)
    expect(list.classList.contains('overflow-auto')).toBe(false)
  })

  it('a slot whose number changes in place reads the view state again and shows the new number', async () => {
    const { rerender } = await mount(notice(3, 'team'))
    const reads = () => shell.invoke.mock.calls.filter(([cmd]) => cmd === 'view_states').length
    expect(reads()).toBe(1)
    rerender(<LibrarySlot slotId="slot-7" number={3} />)
    await screen.findByRole('region', { name: 'Library 3' })
    await waitFor(() => expect(reads()).toBe(2))
    expect(screen.queryByRole('button', { name: 'team' })).toBeNull()
  })

  it('a pointer-down inside reports the slot focus for find-and-focus', async () => {
    await mount(notice(3, null))
    fireEvent.pointerDown(screen.getByRole('region', { name: 'Items' }))
    expect(shell.invoke).toHaveBeenCalledWith('slot_focus_report', expect.objectContaining({ slotId: 'slot-7' }))
  })

  it('two library slots in a window: one library change or one window focus with its focus entry reads each query once', async () => {
    shell.viewStates = async () => viewStates(notice(3, null))
    render(
      <>
        <LibrarySlot slotId="slot-1" number={1} />
        <LibrarySlot slotId="slot-7" number={2} />
      </>,
    )
    await waitFor(() => expect(screen.getAllByRole('region', { name: 'Details' })).toHaveLength(2))
    const statusReads = () => daemon.busCommand.mock.calls.filter(([n]) => n === 'library.status').length
    await waitFor(() => expect(statusReads()).toBe(1))
    expect(daemon.libraryChanged.size).toBe(1)
    act(() => {
      for (const { cb } of daemon.libraryChanged) cb()
    })
    await waitFor(() => expect(statusReads()).toBe(2))
    // Each step ends one macrotask turn later — the end of the task the focus change ran in — with every read settled.
    const settle = async () => {
      await act(async () => {
        await new Promise(resolve => setTimeout(resolve, 0))
      })
    }
    act(() => {
      fireEvent.focus(window)
    })
    await waitFor(() => expect(statusReads()).toBe(3))
    await settle()
    act(() => {
      fireEvent.focus(window)
      screen.getByRole('button', { name: 'Library 2' }).focus()
    })
    await waitFor(() => expect(statusReads()).toBe(4))
    await settle()
    await settle()
    expect(statusReads()).toBe(4)
  })

  it('reads library.status for the panes and reads it again when the library changes', async () => {
    await mount(notice(3, null))
    await waitFor(() => expect(daemon.busCommand.mock.calls.filter(([n]) => n === 'library.status')).toHaveLength(1))
    act(() => {
      for (const { cb } of daemon.libraryChanged) cb()
    })
    await waitFor(() => expect(daemon.busCommand.mock.calls.filter(([n]) => n === 'library.status')).toHaveLength(2))
  })

  it.each([
    ['one preset', ['team/p.yaml'], ['preset'], 'team/p.yaml', 'false'],
    // ADR-0520 decision 1: the built-in is written like any mount.
    ['a built-in preset', ['built-in/presets/default.yaml'], ['preset'], 'built-in/presets/default.yaml', 'false'],
  ])('the right pane is the preset editor when the selection is %s', async (_what, selection, kinds, path, readOnly) => {
    await mount(notice(3, 'team', { state: { ...notice(3, 'team').state, selection, selection_kinds: kinds } }))
    const pane = screen.getByRole('region', { name: 'Details' })
    const editor = pane.querySelector('[data-testid="preset-editor"]')!
    expect(editor.getAttribute('data-path')).toBe(path)
    expect(editor.getAttribute('data-read-only')).toBe(readOnly)
    expect(pane.querySelector('[data-testid="detail-pane"]')).toBeNull()
  })

  // ADR-0569: a rename does this to the editor of the old path.
  it('the focus in an editor that gives way to the one of another path goes to the list; one that has left it stays', async () => {
    const chosen = (revision: number, path: string) => notice(revision, 'team', { state: { ...notice(revision, 'team').state, selection: [path], selection_kinds: ['preset'] } })
    await mount(chosen(3, 'team/a.yaml'))
    const lockButton = () => screen.getByRole('button', { name: 'toggle lock' })
    const show = (revision: number, path: string) => act(async () => shell.handlers.get('library-view:updated')!({ payload: chosen(revision, path) }))
    act(() => lockButton().focus())
    await show(4, 'team/b.yaml')
    expect(document.querySelector('[data-testid="preset-editor"]')!.getAttribute('data-path')).toBe('team/b.yaml')
    expect(document.activeElement).toBe(screen.getByTestId('list-pane'))
    const back = screen.getByRole('region', { name: 'Library 2' })
    act(() => back.focus())
    await show(5, 'team/c.yaml')
    expect(document.activeElement).toBe(back)
  })

  it('the preset editor is read-only in a mount library.status does not call writable', async () => {
    daemon.busCommand.mockImplementation(async name =>
      name === 'library.status'
        ? { mounts: [{ name: 'team', path: 'C:/t', default: false, builtin: false, writable: false, state: 'ok' }] }
        : {},
    )
    await mount(notice(3, 'team', { state: { ...notice(3, 'team').state, selection: ['team/p.yaml'], selection_kinds: ['preset'] } }))
    const pane = screen.getByRole('region', { name: 'Details' })
    await waitFor(() => expect(pane.querySelector('[data-testid="preset-editor"]')!.getAttribute('data-read-only')).toBe('true'))
  })

  it.each([
    ['two presets', ['team/p.yaml', 'team/q.yaml'], ['preset']],
    ['a revealed preset (kinds not reported)', ['team/p.yaml'], []],
    ['one instruction', ['team/a.md'], ['instruction']],
  ])('the right pane stays the detail pane for %s', async (_what, selection, kinds) => {
    await mount(notice(3, 'team', { state: { ...notice(3, 'team').state, selection, selection_kinds: kinds } }))
    const pane = screen.getByRole('region', { name: 'Details' })
    expect(pane.querySelector('[data-testid="detail-pane"]')).not.toBeNull()
    expect(pane.querySelector('[data-testid="preset-editor"]')).toBeNull()
  })

  // ADR-0524: the lock is the number's — kept in the shell's view state; this pane draws what it says.
  it('locked, the editor keeps its preset across a selection change; the lock toggles through libraryView.setLock; unlocked it shows the selection', async () => {
    const state = (locked: string | null, selection: string[], kinds: string[]) => ({
      ...notice(3, 'team').state,
      selection,
      selection_kinds: kinds,
      locked,
    })
    await mount(notice(3, 'team', { state: state('team/a.yaml', ['team/b.md'], ['instruction']) }))
    const pane = screen.getByRole('region', { name: 'Details' })
    const editor = () => pane.querySelector('[data-testid="preset-editor"]')
    expect(editor()!.getAttribute('data-path')).toBe('team/a.yaml')
    expect(editor()!.getAttribute('data-locked')).toBe('true')
    fireEvent.click(screen.getByRole('button', { name: 'toggle lock' }))
    await waitFor(() => expect(screenCalls()).toContainEqual({ name: 'libraryView.setLock', args: { number: 2, locked: false } }))
    act(() => shell.handlers.get('library-view:updated')?.({ payload: notice(4, 'team', { state: state(null, ['team/c.yaml'], ['preset']) }) }))
    expect(editor()!.getAttribute('data-path')).toBe('team/c.yaml')
    expect(editor()!.getAttribute('data-locked')).toBe('false')
    fireEvent.click(screen.getByRole('button', { name: 'toggle lock' }))
    await waitFor(() => expect(screenCalls()).toContainEqual({ name: 'libraryView.setLock', args: { number: 2, locked: true } }))
  })

  it('a locked preset that is gone sends the unlock guarded by its path', async () => {
    await mount(
      notice(3, 'team', { state: { ...notice(3, 'team').state, selection: ['team/b.yaml'], selection_kinds: ['preset'], locked: 'team/a.yaml' } }),
    )
    fireEvent.click(screen.getByRole('button', { name: 'preset gone' }))
    await waitFor(() =>
      expect(screenCalls()).toContainEqual({ name: 'libraryView.setLock', args: { number: 2, locked: false, path: 'team/a.yaml' } }),
    )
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

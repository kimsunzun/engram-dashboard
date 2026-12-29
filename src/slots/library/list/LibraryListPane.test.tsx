import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'

import type { LibraryListOk, LibraryRenameOk, LibraryStatusOk } from '../../../api/busTypes'

const shell = vi.hoisted(() => ({ invoke: vi.fn(async (_cmd: string, _args?: unknown): Promise<unknown> => ({ opened: true })) }))
vi.mock('@tauri-apps/api/core', () => ({ invoke: (cmd: string, args?: unknown) => shell.invoke(cmd, args) }))

const daemon = vi.hoisted(() => ({ busCommand: vi.fn(async (_name: string, _args: unknown): Promise<unknown> => ({})) }))
vi.mock('../../../api/clientFactory', () => ({
  agentClient: { busCommand: (name: string, args: unknown) => daemon.busCommand(name, args) },
}))

const graph = vi.hoisted(() => ({ show: vi.fn(async (_target: unknown): Promise<void> => {}) }))
vi.mock('../../../commands/referenceGraphCommands', async importOriginal => ({
  ...(await importOriginal<typeof import('../../../commands/referenceGraphCommands')>()),
  showInReferenceGraph: (target: unknown) => graph.show(target),
}))

import { BusCommandError, OutcomeUnknownError } from '../../../api/agentClient'
import { installFakeDraftShell, removeFakeDraftShell } from '../../../api/testing/fakeDraftShell'
import { LIBRARY_COMMANDS } from './listCommands'
import { __resetRegistryForTest, CommandFailure, getCommand } from '../../../commands/registry'
import type { LibraryActions } from '../libraryActions'
import { clearLibraryQueriesForTest, invalidateLibrary, LibraryQueryProvider } from '../libraryQueries'
import type { LibraryViewState } from '../libraryViewStore'
import type { LibraryPaneProps } from '../paneProps'
import { pressButton } from '../../../components/ui/testing/pressButton'
import { installKeybindings } from '../../../commands/keybindings'
import LibraryListPane, { INDEXING_CUE_DELAY_MS, SEARCH_DELAY_MS } from './LibraryListPane'
import { classSpecificity, selectionFills } from '../../../styles/testing/selectionFills'
import listCss from './libraryList.css?raw'
import { letGoOfHandle, longPress, mainPointer, tap, tapAgain } from '../../../device/testing/finger'

type Row = LibraryListOk['rows'][number]

// The virtual window draws the rows that fit the scroll box's height; jsdom lays nothing out.
const clientHeight = Object.getOwnPropertyDescriptor(HTMLElement.prototype, 'clientHeight')
beforeAll(() => {
  Object.defineProperty(HTMLElement.prototype, 'clientHeight', { configurable: true, get: () => 600 })
})
afterAll(() => {
  if (clientHeight) Object.defineProperty(HTMLElement.prototype, 'clientHeight', clientHeight)
})

function row(path: string, kind: Row['kind'], extra: Partial<Row> = {}): Row {
  return { path, kind, name: path.split('/').pop()!, references: 0, description: '', ...extra }
}

const slotMenu = vi.fn()

let listAnswer: (args: { folder?: string | null; query?: string | null; kinds?: string[] | null }) => Promise<LibraryListOk>

function answer(rows: Row[], folders: LibraryListOk['folders'] = [], unavailable: LibraryListOk['unavailable'] = []): LibraryListOk {
  return { rows, folders, unavailable }
}

const STATUS: LibraryStatusOk = {
  daemon_id: 'd',
  config: '',
  suggested_new: '',
  root_generation: 1n,
  mounts: [
    { name: 'm', path: 'C:/m', default: true, builtin: false, writable: true, state: 'ok' },
    { name: 'built-in', path: 'C:/b', default: false, builtin: true, writable: true, state: 'ok' },
  ],
}

function viewState(over: Partial<LibraryViewState> = {}): LibraryViewState {
  return {
    folder: 'm',
    selection: [],
    selection_kinds: [],
    expanded: [],
    show_builtin: true,
    widths: [],
    sort_column: null,
    sort_descending: false,
    filter: [],
    locked: null,
    ...over,
  }
}

function makeActions() {
  return {
    navigate: vi.fn(async (_folder: string | null) => {}),
    back: vi.fn(async () => true),
    forward: vi.fn(async () => true),
    select: vi.fn(async (_paths: string[], _kinds: string[]) => {}),
    setLayout: vi.fn(async (_change: unknown) => {}),
    reveal: vi.fn(async (_path: string) => {}),
    setCollapse: vi.fn(async () => {}),
  } satisfies LibraryActions
}

const STATUS_READ: LibraryPaneProps['status'] = { data: STATUS, error: null, isPending: false, isFetching: false }

/** `rerender` keeps the last status it was given. */
function renderPane(over: Partial<LibraryViewState> = {}, status: LibraryPaneProps['status'] = STATUS_READ) {
  const actions = makeActions()
  let shownStatus = status
  const props = (v: Partial<LibraryViewState>): LibraryPaneProps => ({
    number: 2,
    view: viewState(v),
    status: shownStatus,
    actions,
  })
  // Inside a library slot's root, which (like `LayoutLeaf`) has its own context menu.
  const ui = (v: Partial<LibraryViewState>) => (
    <LibraryQueryProvider>
      <div data-library-slot="2" onContextMenu={slotMenu}>
        <LibraryListPane {...props(v)} />
      </div>
    </LibraryQueryProvider>
  )
  const result = render(ui(over))
  return {
    actions,
    unmount: result.unmount,
    rerender: (v: Partial<LibraryViewState>, s?: LibraryPaneProps['status']) => {
      if (s) shownStatus = s
      result.rerender(ui(v))
    },
  }
}

const rowPaths = () => [...document.querySelectorAll('[data-library-list-row]')].map(r => r.getAttribute('data-library-list-row'))
const rowOf = (path: string) =>
  [...document.querySelectorAll<HTMLElement>('[data-library-list-row]')].find(r => r.getAttribute('data-library-list-row') === path)!
/** What `library.rename` answers: one row; only a `done` one has pairs. */
function renameAnswer(path: string, name: string, refusal?: { status: 'conflict' | 'failed'; code: string; args: unknown }): LibraryRenameOk {
  const to = path.slice(0, path.lastIndexOf('/') + 1) + name
  const none = { detached: [], written: [], skipped: [], trees: [], agents: [], stopped: null, new_agent_preset: null }
  return refusal === undefined
    ? { ...none, items: [{ path, status: 'done', to, trashed: [], original: null, left: [], code: null, args: null }], mapping: [{ from: path, to, exact: false }] }
    : { ...none, items: [{ path, to: null, trashed: [], original: null, left: [], ...refusal }], mapping: [] }
}
/** `library.rename` done as asked. */
function renamedAs(args: unknown): LibraryRenameOk {
  const { path, name } = args as { path: string; name: string }
  return renameAnswer(path, name)
}
const listCalls = () => daemon.busCommand.mock.calls.filter(([n]) => n === 'library.list').map(([, a]) => a)
const menuItem = (id: string) => document.querySelector(`[data-library-list-menu-item="${id}"]`) as HTMLElement
const body = () => document.querySelector('[data-library-list-body]') as HTMLElement

beforeEach(() => {
  __resetRegistryForTest()
  slotMenu.mockClear()
  shell.invoke.mockClear()
  daemon.busCommand.mockReset()
  daemon.busCommand.mockImplementation(async (name, args) => {
    if (name === 'library.list') return listAnswer(args as Parameters<typeof listAnswer>[0])
    if (name === 'library.refresh') return { changed: 0, problems: [], no_kind: [], skipped_links: [], errors: [] }
    return {}
  })
  listAnswer = async () =>
    answer(
      [
        row('m/b.md', 'Instruction', { references: 3, description: 'Rules for b' }),
        row('m/a.yaml', 'Preset'),
        row('m/skill', 'Skill', { description: 'A skill' }),
      ],
      [{ path: 'm/sub', name: 'sub' }],
    )
})

afterEach(() => {
  cleanup()
  clearLibraryQueriesForTest()
  vi.useRealTimers()
})

describe('LibraryListPane — the folder list (PRD R12)', () => {
  it('a preset with an unsaved draft carries ● after its name, kept by drafts:changed (SD9)', async () => {
    const drafts = installFakeDraftShell()
    try {
      renderPane()
      await waitFor(() => expect(rowPaths()).toEqual(['m/skill', 'm/sub', 'm/a.yaml', 'm/b.md']))
      await waitFor(() => expect(drafts.callsOf('draft_list')).toEqual([{ daemonId: 'd' }]))
      expect(document.querySelector('[data-library-list-unsaved]')).toBeNull()
      act(() => drafts.emit('drafts:changed', { daemon_id: 'd', path: 'M/A.yaml', dirty: true, saving: false }))
      await waitFor(() => expect(rowOf('m/a.yaml').querySelector('[data-library-list-unsaved]')).not.toBeNull())
      expect(document.querySelectorAll('[data-library-list-unsaved]')).toHaveLength(1)
      act(() => drafts.emit('drafts:changed', { daemon_id: 'd', path: 'm/a.yaml', dirty: false, saving: false }))
      await waitFor(() => expect(document.querySelector('[data-library-list-unsaved]')).toBeNull())
    } finally {
      removeFakeDraftShell()
    }
  })

  it("draws the folder's items: folders first, the kind word, references, the description or a dimmed 'No description'", async () => {
    renderPane()
    await waitFor(() => expect(rowPaths()).toEqual(['m/skill', 'm/sub', 'm/a.yaml', 'm/b.md']))
    expect(listCalls()).toEqual([{ folder: 'm', query: null, kinds: null }])
    const b = rowOf('m/b.md')
    expect(b.textContent).toContain('Instruction')
    expect(b.textContent).toContain('Rules for b')
    expect(b.querySelectorAll('[role="gridcell"]')[2].textContent).toBe('3')
    const a = rowOf('m/a.yaml')
    expect(a.querySelector('.library-list-dimmed')?.textContent).toBe('No description')
    expect(rowOf('m/sub').textContent).not.toContain('No description')
  })

  it("a long name's span: min-w-0 · overflow-hidden · text-ellipsis · whitespace-pre, not shrink-0, the whole name as text and title; the description has flex-1", async () => {
    const name = '  a  very long instruction name that does not fit.md'
    listAnswer = async () => answer([row(`m/${name}`, 'Instruction', { description: 'Rules' })])
    renderPane()
    await waitFor(() => expect(rowPaths()).toEqual([`m/${name}`]))
    const shown = rowOf(`m/${name}`).querySelector(`[title="${name}"]`) as HTMLElement
    expect(shown.textContent).toBe(name)
    for (const c of ['min-w-0', 'overflow-hidden', 'text-ellipsis', 'whitespace-pre']) expect(shown.classList.contains(c)).toBe(true)
    expect(shown.classList.contains('shrink-0')).toBe(false)
    const description = screen.getByText('Rules').closest('span.truncate') as HTMLElement
    expect(description.classList.contains('flex-1')).toBe(true)
  })

  it('at the top a mount shows its state cue with the reason as tooltip; the built-in goes last; Show built-in off hides it', async () => {
    listAnswer = async () =>
      answer([], [
        { path: 'built-in', name: 'built-in', state: 'ok' },
        { path: 'team', name: 'team', state: 'unreadable', state_why: 'access denied' },
        { path: 'alpha', name: 'alpha', state: 'ok' },
      ])
    const { rerender } = renderPane({ folder: null })
    await waitFor(() => expect(rowPaths()).toEqual(['alpha', 'team', 'built-in']))
    const cue = screen.getByTitle('(unreadable) — access denied')
    expect(cue.textContent).toBe('(unreadable)')
    rerender({ folder: null, show_builtin: false })
    expect(rowPaths()).toEqual(['alpha', 'team'])
  })

  // T-340 (9)
  it('a broken row shows its reason in words, as the blocked launch does, in place of the description', async () => {
    listAnswer = async () => answer([row('m/x.yaml', null, { state: { code: 'yaml-syntax', args: { message: 'bad indent' } } })])
    renderPane()
    await waitFor(() => expect(rowOf('m/x.yaml')).toBeTruthy())
    expect(rowOf('m/x.yaml').textContent).toContain('Cannot be read: YAML syntax error (bad indent)')
    expect(rowOf('m/x.yaml').textContent).not.toContain('yaml-syntax')
    expect(rowOf('m/x.yaml').textContent).toContain('Unknown')
  })

  it("a broken row's warning: flex-1 · min-w-3 · overflow-hidden (it takes the room the name leaves, at least its icon), its text truncate, the whole warning as title", async () => {
    listAnswer = async () => answer([row('m/x.yaml', null, { state: { code: 'yaml-syntax', args: {} } })])
    renderPane()
    await waitFor(() => expect(rowOf('m/x.yaml')).toBeTruthy())
    const cue = screen.getByTitle('Cannot be read: YAML syntax error')
    for (const c of ['flex-1', 'min-w-3', 'overflow-hidden']) expect(cue.classList.contains(c)).toBe(true)
    expect(cue.classList.contains('shrink-0')).toBe(false)
    expect(screen.getByText('Cannot be read: YAML syntax error').classList.contains('truncate')).toBe(true)
  })

  it('an empty folder shows its one line; with a filter on, the filter line', async () => {
    listAnswer = async () => answer([])
    const { rerender } = renderPane()
    expect(await screen.findByText('This folder is empty.')).toBeTruthy()
    rerender({ filter: ['preset'] })
    expect(await screen.findByText('Nothing here matches the filter.')).toBeTruthy()
  })

  it('a refused read shows its reason', async () => {
    listAnswer = async () => {
      throw new BusCommandError({ code: 'CONFLICT', message: 'mount m cannot be read', args: { code: 'library-unavailable' } })
    }
    renderPane()
    expect(await screen.findByText('The folder could not be listed: CONFLICT: mount m cannot be read')).toBeTruthy()
  })

  it('a refused read\'s line has wrap-anywhere, so a long path in it wraps inside the pane', async () => {
    listAnswer = async () => {
      throw new BusCommandError({ code: 'CONFLICT', message: 'mount m cannot be read', args: { code: 'library-unavailable' } })
    }
    renderPane()
    const line = await screen.findByText('The folder could not be listed: CONFLICT: mount m cannot be read')
    expect(line.classList.contains('wrap-anywhere')).toBe(true)
  })

  it("the header row sits inside the list body (the one scroll box), sticky at its top, in a table min-width 320 px (84 + 120 + 84 + 32)", async () => {
    renderPane()
    await waitFor(() => expect(rowPaths().length).toBeGreaterThan(0))
    const header = body().querySelector('[role="columnheader"]')?.closest('[role="row"]') as HTMLElement | null
    expect(header).not.toBeNull()
    expect(header!.classList.contains('sticky')).toBe(true)
    expect(header!.classList.contains('top-0')).toBe(true)
    expect((body().firstElementChild as HTMLElement).style.minWidth).toBe('320px')
  })

  it('the first row starts 36 px down, under the header (style.top)', async () => {
    renderPane()
    await waitFor(() => expect(rowPaths()[0]).toBe('m/skill'))
    expect(rowOf('m/skill').style.top).toBe('36px')
  })

  it("a right-click on the header goes to the slot's menu, not the list's", async () => {
    renderPane()
    await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
    fireEvent.contextMenu(screen.getByRole('columnheader', { name: /Kind/ }))
    expect(slotMenu).toHaveBeenCalledTimes(1)
    expect(menuItem('refresh')).toBeNull()
  })

  it('an action notice, a read failure and the not-searched lines share one box (shrink-0 · max-h-[40%] · overflow-y-auto, beside the grid), in that order', async () => {
    // Only the search's own answer has the lines: with them in the first answer too, they show as its placeholder while the search is
    //   still out, and a refusal that overtakes it leaves no lines (T-292).
    const lines: LibraryListOk['unavailable'] = [{ mount: 'team', state: 'missing', why: 'C:/gone' }, { mount: 'other', state: 'missing', why: 'C:/other' }]
    listAnswer = async args => answer([], [], args.query === 'x' ? lines : [])
    renderPane({ folder: null })
    fireEvent.change(screen.getByRole('searchbox', { name: 'Search' }), { target: { value: 'x' } })
    await screen.findByText('team was not searched (missing)')
    // A refresh that met errors (the action notice), whose re-read is then refused (the read failure) — the last answer's lines stay.
    daemon.busCommand.mockImplementation(async (name, args) => {
      if (name === 'library.list') return listAnswer(args as Parameters<typeof listAnswer>[0])
      if (name === 'library.refresh') return { changed: 0, problems: [], no_kind: [], skipped_links: [], errors: ['C:/gone: access denied'] }
      return {}
    })
    listAnswer = async () => {
      throw new BusCommandError({ code: 'CONFLICT', message: 'mount m cannot be read', args: { code: 'library-unavailable' } })
    }
    fireEvent.contextMenu(body())
    fireEvent.click(menuItem('refresh'))
    const notice = await screen.findByRole('alert')
    const failed = await screen.findByText('The folder could not be listed: CONFLICT: mount m cannot be read')
    const box = notice.closest('[data-library-list-notices]') as HTMLElement
    expect(box).not.toBeNull()
    for (const c of ['shrink-0', 'max-h-[40%]', 'overflow-y-auto']) expect(box.classList.contains(c)).toBe(true)
    expect([...box.children]).toEqual([
      notice,
      failed,
      screen.getByText('team was not searched (missing)'),
      screen.getByText('other was not searched (missing)'),
    ])
    expect(notice.textContent).toContain('Refresh met 1 errors.')
    expect(box.parentElement!.querySelector(':scope > [role="grid"]')).not.toBeNull()
  })

  it("the focus-look selectors (.library-list-body:focus-within …) match the selected focused row while the list body holds the focus, not while a header sort button does", async () => {
    const selectors = [...listCss.replace(/\/\*[\s\S]*?\*\//g, '').matchAll(/([^{}]+)\{/g)]
      .flatMap(m => m[1].split(','))
      .map(s => s.trim())
      .filter(s => s.includes('.library-list-body:focus-within'))
    expect(selectors.length).toBe(2)
    renderPane({ selection: ['m/b.md'] })
    await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
    fireEvent.click(rowOf('m/b.md'))
    const matching = () => selectors.filter(s => rowOf('m/b.md').matches(s)).length
    const { active, inactive } = selectionFills(listCss)
    expect(classSpecificity(active)).toBeGreaterThan(classSpecificity(inactive))
    act(() => body().focus())
    expect(matching()).toBe(2)
    expect([rowOf('m/b.md').matches(active), rowOf('m/b.md').matches(inactive)]).toEqual([true, true])
    act(() => (screen.getByRole('columnheader', { name: /Kind/ }).querySelector('button') as HTMLButtonElement).focus())
    expect(matching()).toBe(0)
    expect([rowOf('m/b.md').matches(active), rowOf('m/b.md').matches(inactive)]).toEqual([false, true])
  })
})

describe('LibraryListPane — selection and opening', () => {
  it('a click selects one item with its kind; Ctrl adds to the selection; Shift takes the range from the last click', async () => {
    const { actions, rerender } = renderPane()
    await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
    fireEvent.click(rowOf('m/sub'))
    expect(actions.select).toHaveBeenLastCalledWith(['m/sub'], ['folder'])
    fireEvent.click(rowOf('m/b.md'), { shiftKey: true })
    expect(actions.select).toHaveBeenLastCalledWith(['m/sub', 'm/a.yaml', 'm/b.md'], ['folder', 'preset', 'instruction'])
    // The writes settle, then the shell's notice brings its selection.
    await act(async () => {})
    rerender({ selection: ['m/sub'] })
    fireEvent.click(rowOf('m/skill'), { ctrlKey: true })
    expect(actions.select).toHaveBeenLastCalledWith(['m/sub', 'm/skill'], ['folder', 'skill'])
    rerender({ selection: ['m/sub', 'm/skill'] })
    fireEvent.click(rowOf('m/sub'), { ctrlKey: true })
    expect(actions.select).toHaveBeenLastCalledWith(['m/skill'], ['skill'])
  })

  it("draws the shell's selection and the one focused row", async () => {
    renderPane({ selection: ['m/a.yaml', 'm/b.md'] })
    await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
    expect(rowOf('m/a.yaml').getAttribute('aria-selected')).toBe('true')
    expect(rowOf('m/sub').getAttribute('aria-selected')).toBe('false')
    fireEvent.click(rowOf('m/b.md'), { ctrlKey: true })
    expect(rowOf('m/b.md').hasAttribute('data-focused')).toBe(true)
    expect(rowOf('m/a.yaml').hasAttribute('data-focused')).toBe(false)
  })

  it('a click on empty space clears the selection', async () => {
    const { actions } = renderPane({ selection: ['m/b.md'] })
    await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
    fireEvent.click(body())
    expect(actions.select).toHaveBeenLastCalledWith([], [])
  })

  it("a click on the table under the rows (the data-library-list-background wrapper) or on an empty folder's line clears the selection", async () => {
    const { actions, rerender } = renderPane({ selection: ['m/b.md'] })
    await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
    fireEvent.click(body().querySelector('[data-library-list-background]')!)
    expect(actions.select).toHaveBeenCalledTimes(1)
    expect(actions.select).toHaveBeenLastCalledWith([], [])
    listAnswer = async () => answer([])
    rerender({ folder: 'm/sub', selection: ['m/b.md'] })
    fireEvent.click(await screen.findByText('This folder is empty.'))
    expect(actions.select).toHaveBeenCalledTimes(2)
    expect(actions.select).toHaveBeenLastCalledWith([], [])
  })

  it('a double-click enters a folder or a skill folder, opens a file in the OS default app, and leaves a preset to its selection', async () => {
    const { actions } = renderPane()
    await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
    fireEvent.doubleClick(rowOf('m/sub'))
    fireEvent.doubleClick(rowOf('m/skill'))
    expect(actions.navigate.mock.calls).toEqual([['m/sub'], ['m/skill']])
    fireEvent.doubleClick(rowOf('m/b.md'))
    fireEvent.doubleClick(rowOf('m/a.yaml'))
    expect(shell.invoke.mock.calls).toEqual([['os_open_path', { file: { path: 'm/b.md', skill_folder: null } }]])
  })

  describe('by finger', () => {
    beforeEach(() => mainPointer('finger'))
    afterEach(() => {
      vi.unstubAllGlobals()
    })

    it('one tap selects a folder and enters it; the rest of a double tap does nothing', async () => {
      const { actions } = renderPane()
      await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
      tap(rowOf('m/sub'), 1000)
      tapAgain(rowOf('m/b.md'), 1000)
      expect(actions.select.mock.calls.map(([paths]) => paths)).toEqual([['m/sub']])
      expect(actions.navigate.mock.calls).toEqual([['m/sub']])
      expect(shell.invoke).not.toHaveBeenCalled()
    })

    it("a double tap on a hit's location goes there and opens neither that row nor the one that comes under the finger", async () => {
      listAnswer = async () => answer([row('m/sub/x.md', 'Instruction')])
      const { actions } = renderPane()
      fireEvent.change(screen.getByRole('searchbox', { name: 'Search' }), { target: { value: 'x' } })
      const link = await screen.findByRole('button', { name: 'm/sub' }, { timeout: 5000 })
      tap(link, 1000)
      tapAgain(link, 1000)
      expect(actions.navigate.mock.calls.every(([to]) => to === 'm/sub')).toBe(true)
      expect(actions.select).not.toHaveBeenCalled()
      tap(rowOf('m/sub/x.md'), 1200)
      expect(shell.invoke).not.toHaveBeenCalled()
      tap(rowOf('m/sub/x.md'), 2000)
      expect(shell.invoke.mock.calls).toEqual([['os_open_path', { file: { path: 'm/sub/x.md', skill_folder: null } }]])
    })

    it('a tap that closes a menu does not enter the folder it lands on', async () => {
      const { actions } = renderPane()
      await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
      longPress(rowOf('m/b.md'))
      expect(screen.queryByRole('menu')).not.toBeNull()
      tap(rowOf('m/sub'), 1000)
      expect(screen.queryByRole('menu')).toBeNull()
      expect(actions.navigate).not.toHaveBeenCalled()
    })
  })

  it('a refused view write shows its reason in a line that can be dismissed', async () => {
    const { actions } = renderPane()
    vi.spyOn(console, 'error').mockImplementation(() => {})
    actions.select.mockRejectedValueOnce(new Error('layout lock poisoned'))
    await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
    fireEvent.click(rowOf('m/b.md'))
    const alert = await screen.findByRole('alert')
    expect(alert.textContent).toContain('The library view could not be changed: layout lock poisoned')
    fireEvent.click(screen.getByRole('button', { name: 'Dismiss' }))
    expect(screen.queryByRole('alert')).toBeNull()
  })
})

describe('LibraryListPane — sort and filter (PRD R12 · R13)', () => {
  it('a header press sorts by that column, again reverses; the arrow is on the sorted column only; References does not sort', async () => {
    const { actions, rerender } = renderPane()
    await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
    fireEvent.click(screen.getByRole('button', { name: 'Kind' }))
    expect(actions.setLayout).toHaveBeenLastCalledWith({ sort_column: 'kind', sort_descending: false })
    rerender({ sort_column: 'kind', sort_descending: false })
    expect(screen.getByRole('columnheader', { name: /Kind/ }).getAttribute('aria-sort')).toBe('ascending')
    expect(screen.getByRole('columnheader', { name: /Name/ }).getAttribute('aria-sort')).toBe('none')
    expect(rowPaths()).toEqual(['m/skill', 'm/sub', 'm/b.md', 'm/a.yaml'])
    fireEvent.click(screen.getByRole('button', { name: /Kind/ }))
    expect(actions.setLayout).toHaveBeenLastCalledWith({ sort_column: 'kind', sort_descending: true })
    expect(screen.queryByRole('button', { name: 'References' })).toBeNull()
  })

  it('the list asks only the checked kinds — a skill with its SKILL.md kind', async () => {
    renderPane({ filter: ['skill', 'preset'] })
    await waitFor(() => expect(listCalls()).toEqual([{ folder: 'm', query: null, kinds: ['Skill', 'SkillFile', 'Preset'] }]))
  })

  it('Filter ▾ holds a check per kind and "Remove all filters"; a check writes the filter in its fixed order', async () => {
    const { actions } = renderPane({ filter: ['preset'] })
    fireEvent.click(screen.getByRole('button', { name: /Filter/ }))
    expect(menuItem('preset').getAttribute('aria-checked')).toBe('true')
    expect(menuItem('hook').getAttribute('aria-checked')).toBe('false')
    fireEvent.click(menuItem('instruction'))
    expect(actions.setLayout).toHaveBeenLastCalledWith({ filter: ['instruction', 'preset'] })
    fireEvent.click(screen.getByRole('button', { name: /Filter/ }))
    fireEvent.click(menuItem('remove-all'))
    expect(actions.setLayout).toHaveBeenLastCalledWith({ filter: [] })
  })

  it('a second press on Filter ▾ closes its menu, and the button says whether it is open — not while another menu is', async () => {
    renderPane()
    await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
    const filter = screen.getByRole('button', { name: /Filter/ })
    expect(filter.getAttribute('aria-expanded')).toBe('false')
    pressButton(filter)
    expect([screen.queryByRole('menu') !== null, filter.getAttribute('aria-expanded')]).toEqual([true, 'true'])
    pressButton(filter)
    expect([screen.queryByRole('menu'), filter.getAttribute('aria-expanded')]).toEqual([null, 'false'])
    pressButton(filter)
    expect(screen.queryByRole('menu')).not.toBeNull()
    fireEvent.mouseDown(document.body)
    fireEvent.contextMenu(rowOf('m/b.md'))
    expect([screen.queryByRole('menu') !== null, filter.getAttribute('aria-expanded')]).toEqual([true, 'false'])
  })

  it('the Filter button reads as pressed only while a filter is on', async () => {
    const { rerender } = renderPane()
    const filter = () => screen.getByRole('button', { name: 'Filter' })
    expect(filter().getAttribute('aria-pressed')).toBeNull()
    rerender({ filter: ['preset'] })
    expect(filter().getAttribute('aria-pressed')).toBe('true')
  })

  it('Filter ▾ with no room below opens its menu above the button, clear of it', async () => {
    renderPane()
    await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
    const filter = screen.getByRole('button', { name: /Filter/ })
    const bottom = window.innerHeight
    const rects = vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
      if (this.getAttribute('role') === 'menu') return new DOMRect(0, 0, 150, 100)
      return this === filter ? new DOMRect(40, bottom - 30, 60, 20) : new DOMRect(0, 0, 300, bottom)
    })
    fireEvent.click(filter)
    const box = document.querySelector<HTMLElement>('[role="menu"]')!
    expect(parseFloat(box.style.top) + 100).toBeLessThanOrEqual(bottom - 30)
    // At the button's left edge, as a row's keyboard menu.
    expect(box.style.left).toBe('40px')
    rects.mockRestore()
  })
})

describe('LibraryListPane — search (PRD R12 · SD6)', () => {
  beforeEach(() => {
    listAnswer = async args =>
      args.query
        ? answer([row('m/sub/Abc.md', 'Instruction'), row('m/abx.yaml', 'Preset')])
        : answer([row('m/b.md', 'Instruction')], [{ path: 'm/sub', name: 'sub' }])
  })

  it('typing lists the hits over the folder: no folder lines, a Location column, matched characters marked', async () => {
    renderPane()
    fireEvent.change(screen.getByRole('searchbox', { name: 'Search' }), { target: { value: 'ab' } })
    await waitFor(() => expect(rowPaths()).toEqual(['m/sub/Abc.md', 'm/abx.yaml']))
    expect(listCalls()).toContainEqual({ folder: 'm', query: 'ab', kinds: null })
    expect(screen.getByRole('columnheader', { name: /Location/ })).toBeTruthy()
    expect([...rowOf('m/sub/Abc.md').querySelectorAll('mark')].map(m => m.textContent)).toEqual(['Ab'])
  })

  it('pressing a location goes to that folder', async () => {
    const { actions } = renderPane()
    fireEvent.change(screen.getByRole('searchbox', { name: 'Search' }), { target: { value: 'ab' } })
    await waitFor(() => expect(rowOf('m/sub/Abc.md')).toBeTruthy())
    fireEvent.click(screen.getByRole('button', { name: 'm/sub' }))
    expect(actions.navigate).toHaveBeenCalledWith('m/sub')
  })

  it('Esc or the ✕ clears the search and the folder comes back; a folder change clears it too', async () => {
    const { rerender } = renderPane()
    const box = screen.getByRole('searchbox', { name: 'Search' }) as HTMLInputElement
    fireEvent.change(box, { target: { value: 'ab' } })
    await waitFor(() => expect(rowOf('m/abx.yaml')).toBeTruthy())
    fireEvent.keyDown(box, { key: 'Escape' })
    expect(box.value).toBe('')
    await waitFor(() => expect(rowPaths()).toEqual(['m/sub', 'm/b.md']))
    fireEvent.change(box, { target: { value: 'ab' } })
    fireEvent.click(screen.getByRole('button', { name: 'Clear search' }))
    expect(box.value).toBe('')
    fireEvent.change(box, { target: { value: 'ab' } })
    rerender({ folder: 'm/sub' })
    expect(box.value).toBe('')
  })

  it('no hits = one line naming the term and the folder', async () => {
    listAnswer = async args => answer(args.query ? [] : [row('m/b.md', 'Instruction')])
    renderPane()
    fireEvent.change(screen.getByRole('searchbox', { name: 'Search' }), { target: { value: 'zz' } })
    expect(await screen.findByText('No results for "zz" in m')).toBeTruthy()
  })

  it('a search from the top names the mounts it could not search', async () => {
    listAnswer = async () => answer([], [], [{ mount: 'team', state: 'missing', why: 'C:/gone' }])
    renderPane({ folder: null })
    fireEvent.change(screen.getByRole('searchbox', { name: 'Search' }), { target: { value: 'x' } })
    const line = await screen.findByText('team was not searched (missing)')
    expect(line.getAttribute('title')).toBe('C:/gone')
    expect(await screen.findByText('No results for "x" in Library 2')).toBeTruthy()
  })
})

describe('LibraryListPane — New and Refresh (PRD R17)', () => {
  function openNewMenu(): void {
    fireEvent.contextMenu(body())
    fireEvent.mouseEnter(document.querySelector('[data-library-list-menu-container="new"]')!)
  }

  it('New ▸ Markdown makes the next free English name, selects it, and Enter in its name field renames it', async () => {
    let made = false
    listAnswer = async () =>
      answer([row('m/New markdown.md', 'Instruction'), ...(made ? [row('m/New markdown (2).md', 'Instruction')] : [])])
    daemon.busCommand.mockImplementation(async (name, args) => {
      if (name === 'library.list') return listAnswer(args as Parameters<typeof listAnswer>[0])
      if (name === 'library.newFile') {
        made = true
        return { path: 'm/New markdown (2).md' }
      }
      if (name === 'library.rename') return renamedAs(args)
      return {}
    })
    const { actions } = renderPane()
    await waitFor(() => expect(rowOf('m/New markdown.md')).toBeTruthy())
    openNewMenu()
    fireEvent.click(menuItem('markdown'))
    await waitFor(() => expect(actions.select).toHaveBeenCalledWith(['m/New markdown (2).md'], ['instruction']))
    expect(daemon.busCommand).toHaveBeenCalledWith('library.newFile', { folder: 'm', name: 'New markdown (2).md', kind: 'Markdown', root_generation: 1n })
    const field = (await screen.findByRole('textbox', { name: 'Name' })) as HTMLInputElement
    expect([field.selectionStart, field.selectionEnd]).toEqual([0, 'New markdown (2)'.length])
    // The field has its own fill, so on a selected row it takes the page's colours back (rowStates.css).
    expect(field.classList.contains('row-own-fill')).toBe(true)
    fireEvent.change(field, { target: { value: 'notes.md' } })
    fireEvent.keyDown(field, { key: 'Enter' })
    await waitFor(() => expect(actions.select).toHaveBeenLastCalledWith(['m/notes.md'], ['instruction']))
    expect(daemon.busCommand).toHaveBeenCalledWith('library.rename', { path: 'm/New markdown (2).md', name: 'notes.md', root_generation: 1n })
    expect(screen.queryByRole('textbox', { name: 'Name' })).toBeNull()
  })

  it('a rename whose drafts could not follow tells the person who renamed — the rename stands', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    const drafts = installFakeDraftShell()
    try {
      drafts.refuseNext('draft_apply_map', 'invalid-argument', 'map refused')
      listAnswer = async () => answer([row('m/New markdown.md', 'Instruction')])
      daemon.busCommand.mockImplementation(async (name, args) => {
        if (name === 'library.list') return listAnswer(args as Parameters<typeof listAnswer>[0])
        if (name === 'library.newFile') return { path: 'm/New markdown (2).md' }
        if (name === 'library.rename') {
          return { items: [], mapping: [{ from: 'm/New markdown (2).md', to: 'm/notes.md', exact: false }], detached: [], written: [] }
        }
        return {}
      })
      const { actions } = renderPane()
      await waitFor(() => expect(rowOf('m/New markdown.md')).toBeTruthy())
      openNewMenu()
      fireEvent.click(menuItem('markdown'))
      const field = (await screen.findByRole('textbox', { name: 'Name' })) as HTMLInputElement
      fireEvent.change(field, { target: { value: 'notes.md' } })
      fireEvent.keyDown(field, { key: 'Enter' })
      await waitFor(() => expect(actions.select).toHaveBeenLastCalledWith(['m/notes.md'], ['instruction']))
      expect(drafts.callsOf('draft_apply_map')).toHaveLength(1)
      expect(await screen.findByText('Unsaved drafts still name the old paths: map refused')).toBeTruthy()
    } finally {
      removeFakeDraftShell()
    }
  })

  it('Esc in the name field keeps the default name — no rename', async () => {
    let made = false
    listAnswer = async () => answer([], made ? [{ path: 'm/New folder', name: 'New folder' }] : [])
    daemon.busCommand.mockImplementation(async (name, args) => {
      if (name === 'library.list') return listAnswer(args as Parameters<typeof listAnswer>[0])
      if (name === 'library.newFolder') {
        made = true
        return { path: 'm/New folder' }
      }
      return {}
    })
    renderPane()
    await screen.findByText('This folder is empty.')
    openNewMenu()
    fireEvent.click(menuItem('folder'))
    const field = await screen.findByRole('textbox', { name: 'Name' })
    fireEvent.keyDown(field, { key: 'Escape' })
    expect(screen.queryByRole('textbox', { name: 'Name' })).toBeNull()
    expect(daemon.busCommand.mock.calls.filter(([n]) => n === 'library.rename')).toEqual([])
  })

  it('a name the list did not show (name-exists) moves on to the next number', async () => {
    daemon.busCommand.mockImplementation(async (name, args) => {
      if (name === 'library.list') return listAnswer(args as Parameters<typeof listAnswer>[0])
      if (name === 'library.newFolder' && (args as { name: string }).name === 'New folder') {
        throw new BusCommandError({ code: 'CONFLICT', message: 'taken', args: { code: 'name-exists', args: {} } })
      }
      if (name === 'library.newFolder') return { path: `m/${(args as { name: string }).name}` }
      return {}
    })
    const { actions } = renderPane()
    await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
    openNewMenu()
    fireEvent.click(menuItem('folder'))
    await waitFor(() => expect(actions.select).toHaveBeenCalledWith(['m/New folder (2)'], ['folder']))
  })

  it('a refused New shows its reason', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    daemon.busCommand.mockImplementation(async (name, args) => {
      if (name === 'library.list') return listAnswer(args as Parameters<typeof listAnswer>[0])
      throw new BusCommandError({ code: 'CONFLICT', message: 'no write', args: { code: 'library-write-failed' } })
    })
    renderPane()
    await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
    openNewMenu()
    fireEvent.click(menuItem('preset'))
    expect((await screen.findByRole('alert')).textContent).toContain('Could not create New preset.yaml: CONFLICT: no write')
  })

  it('a New that got no answer says it may have been made, not "Could not create"', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    daemon.busCommand.mockImplementation(async (name, args) => {
      if (name === 'library.list') return listAnswer(args as Parameters<typeof listAnswer>[0])
      throw new OutcomeUnknownError('connection lost')
    })
    renderPane()
    await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
    openNewMenu()
    fireEvent.click(menuItem('preset'))
    const line = (await screen.findByRole('alert')).textContent
    expect(line).toContain('The change may or may not have been made — check the list.')
    expect(line).not.toContain('Could not create')
  })

  it('"hooks.json" is last, left out at a mount\'s top, and makes no name field', async () => {
    const { rerender } = renderPane()
    await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
    openNewMenu()
    const ids = () => [...document.querySelectorAll('[data-library-list-menu-flyout] [data-library-list-menu-item]')].map(e => e.getAttribute('data-library-list-menu-item'))
    expect(ids()).toEqual(['folder', 'markdown', 'settings', 'preset'])
    fireEvent.mouseDown(document.body)
    rerender({ folder: 'm/sub' })
    await waitFor(() => expect(listCalls()).toContainEqual({ folder: 'm/sub', query: null, kinds: null }))
    let made = false
    listAnswer = async () => answer(made ? [row('m/sub/hooks.json', 'HookFile')] : [row('m/sub/a.md', 'Instruction')])
    daemon.busCommand.mockImplementation(async (name, args) => {
      if (name === 'library.list') return listAnswer(args as Parameters<typeof listAnswer>[0])
      if (name === 'library.newFile') {
        made = true
        return { path: 'm/sub/hooks.json' }
      }
      return {}
    })
    openNewMenu()
    expect(ids()).toEqual(['folder', 'markdown', 'settings', 'preset', 'hooks'])
    fireEvent.click(menuItem('hooks'))
    await waitFor(() => expect(daemon.busCommand).toHaveBeenCalledWith('library.newFile', { folder: 'm/sub', name: 'hooks.json', kind: 'Hook', root_generation: 1n }))
    // The made row is drawn — and it has no name field.
    await waitFor(() => expect(rowOf('m/sub/hooks.json')).toBeTruthy())
    expect(screen.queryByRole('textbox', { name: 'Name' })).toBeNull()
  })

  it('New is disabled at the top and in a mount that is not writable, not in the built-in; while searching the menu holds only Refresh', async () => {
    const { rerender } = renderPane({ folder: null })
    const newRow = () => document.querySelector('[data-library-list-menu-container="new"] [role="menuitem"]')!
    fireEvent.contextMenu(body())
    expect(newRow().getAttribute('aria-disabled')).toBe('true')
    fireEvent.mouseDown(document.body)
    // ADR-0520 decision 1: the built-in is written like any mount.
    rerender({ folder: 'built-in' })
    fireEvent.contextMenu(body())
    expect(newRow().getAttribute('aria-disabled')).toBeNull()
    fireEvent.mouseDown(document.body)
    const unwritable: LibraryPaneProps['status'] = {
      ...STATUS_READ,
      data: { ...STATUS, mounts: STATUS.mounts.map(m => (m.name === 'm' ? { ...m, writable: false } : m)) },
    }
    rerender({ folder: 'm' }, unwritable)
    fireEvent.contextMenu(body())
    expect(newRow().getAttribute('aria-disabled')).toBe('true')
    fireEvent.mouseDown(document.body)
    rerender({ folder: 'm' }, STATUS_READ)
    fireEvent.contextMenu(body())
    expect(newRow().getAttribute('aria-disabled')).toBeNull()
    fireEvent.mouseDown(document.body)
    fireEvent.change(screen.getByRole('searchbox', { name: 'Search' }), { target: { value: 'x' } })
    await waitFor(() => expect(listCalls()).toContainEqual({ folder: 'm', query: 'x', kinds: null }))
    fireEvent.contextMenu(body())
    expect(document.querySelector('[data-library-list-menu-container="new"]')).toBeNull()
    expect(menuItem('refresh')).toBeTruthy()
  })

  it('Refresh re-reads the folder from disk (library.refresh) and then the list', async () => {
    renderPane()
    await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
    fireEvent.contextMenu(body())
    fireEvent.click(menuItem('refresh'))
    await waitFor(() => expect(daemon.busCommand).toHaveBeenCalledWith('library.refresh', { folder: 'm' }))
    await waitFor(() => expect(listCalls()).toHaveLength(2))
  })

  it("a row's menu opens it and refreshes; it selects the row first", async () => {
    const { actions } = renderPane()
    await waitFor(() => expect(rowOf('m/sub')).toBeTruthy())
    fireEvent.contextMenu(rowOf('m/sub'))
    expect(actions.select).toHaveBeenLastCalledWith(['m/sub'], ['folder'])
    fireEvent.click(menuItem('open'))
    expect(actions.navigate).toHaveBeenCalledWith('m/sub')
  })
})

// ADR-0515 decision 4: an edited built-in file shows its name in the edited cue and offers "Restore default"; the built-in
//   mount's row offers "Restore deleted defaults" while library.status counts missing shipped files — the LLM's commands.
describe('LibraryListPane — the editable built-in', () => {
  it('an edited built-in file has the edited cue and "Restore default"; an untouched one has neither', async () => {
    listAnswer = async () =>
      answer([
        row('built-in/presets/default.yaml', 'Preset', { default_state: 'edited' }),
        row('built-in/presets/other.yaml', 'Preset', { default_state: 'same' }),
      ])
    renderPane({ folder: 'built-in/presets' })
    await waitFor(() => expect(rowOf('built-in/presets/default.yaml')).toBeTruthy())
    // The cue is on the name as drawn: its colour and its tooltip.
    const nameOf = (path: string) => [...rowOf(path).querySelectorAll<HTMLElement>('span')].find(s => s.textContent === path.split('/').pop())!
    expect(nameOf('built-in/presets/default.yaml').style.color).toBe('var(--cue-edited)')
    expect(nameOf('built-in/presets/default.yaml').title).toBe('default.yaml — Edited — differs from the file Engram ships')
    expect(nameOf('built-in/presets/other.yaml').style.color).toBe('')
    expect(nameOf('built-in/presets/other.yaml').title).toBe('other.yaml')
    expect(rowOf('built-in/presets/default.yaml').querySelector('[data-edited-default]')).not.toBeNull()
    expect(rowOf('built-in/presets/other.yaml').querySelector('[data-edited-default]')).toBeNull()

    fireEvent.contextMenu(rowOf('built-in/presets/other.yaml'))
    expect(menuItem('restore-default')).toBeNull()
    fireEvent.keyDown(document.activeElement ?? document.body, { key: 'Escape' })
    fireEvent.contextMenu(rowOf('built-in/presets/default.yaml'))
    fireEvent.click(menuItem('restore-default'))
    await waitFor(() =>
      expect(daemon.busCommand).toHaveBeenCalledWith('library.restoreDefault', { path: 'built-in/presets/default.yaml' }),
    )
  })

  it('the built-in row offers "Restore deleted defaults" only while files Engram ships are missing', async () => {
    listAnswer = async () => answer([], [{ path: 'built-in', name: 'built-in', state: 'ok' }])
    const missing: LibraryPaneProps['status'] = {
      ...STATUS_READ,
      data: { ...STATUS, mounts: STATUS.mounts.map(m => (m.builtin ? { ...m, deleted_defaults: 2 } : m)) },
    }
    daemon.busCommand.mockImplementation(async (name, args) => {
      if (name === 'library.list') return listAnswer(args as Parameters<typeof listAnswer>[0])
      if (name === 'library.restoreDeletedDefaults') {
        return {
          restored: ['built-in/settings/default.yaml'],
          skipped: [{ path: 'built-in/presets/default.yaml', code: 'library-write-failed', args: { path: 'built-in/presets/default.yaml', why: 'disk full' } }],
        }
      }
      return {}
    })
    renderPane({ folder: null }, missing)
    await waitFor(() => expect(rowOf('built-in')).toBeTruthy())
    fireEvent.contextMenu(rowOf('built-in'))
    fireEvent.click(menuItem('restore-deleted-defaults'))
    await waitFor(() => expect(daemon.busCommand).toHaveBeenCalledWith('library.restoreDeletedDefaults', {}))
    // Failure reporting rule a: what it did not copy back shows here, also when it copied others.
    const notice = await waitFor(() => {
      const line = document.querySelector<HTMLElement>('[data-library-list-notice]')
      expect(line).toBeTruthy()
      return line!
    })
    expect(notice.textContent).toContain('Could not restore 1 deleted defaults (1 restored):')
    expect(notice.textContent).toContain('built-in/presets/default.yaml: library-write-failed — disk full')
    cleanup()
    renderPane({ folder: null })
    await waitFor(() => expect(rowOf('built-in')).toBeTruthy())
    fireEvent.contextMenu(rowOf('built-in'))
    expect(menuItem('restore-deleted-defaults')).toBeNull()
  })
})

describe('LibraryListPane — the ⋮ button of a row (ui-rules R34)', () => {
  const menuBox = () => document.querySelector<HTMLElement>('[role="menu"]')
  const rowsOfMenu = () => [...menuBox()!.querySelectorAll('[role^="menuitem"]')].map(r => r.textContent)
  const more = (name: string) => screen.getByRole('button', { name: `More actions for “${name}”` })

  it.each(['m/sub', 'm/b.md', 'm/a.yaml'])('opens what a right-click on %s opens', async path => {
    renderPane()
    await waitFor(() => expect(rowOf(path)).toBeTruthy())
    fireEvent.contextMenu(rowOf(path), { clientX: 30, clientY: 66 })
    const rightClick = rowsOfMenu()
    expect(rightClick.length).toBeGreaterThan(1)
    fireEvent.mouseDown(document.body)
    expect(menuBox()).toBeNull()
    fireEvent.click(more(path.slice(2)))
    expect(rowsOfMenu()).toEqual(rightClick)
  })

  it('a press selects its row alone, without opening it; on a selected row it keeps the selection; an action runs for its row', async () => {
    const { actions, rerender } = renderPane()
    await waitFor(() => expect(rowOf('m/sub')).toBeTruthy())
    fireEvent.click(more('sub'))
    expect(actions.select.mock.calls).toEqual([[['m/sub'], ['folder']]])
    expect(actions.navigate).not.toHaveBeenCalled()
    fireEvent.click(menuItem('open'))
    expect(actions.navigate).toHaveBeenCalledWith('m/sub')
    expect(actions.select).toHaveBeenCalledTimes(1)
    rerender({ selection: ['m/sub', 'm/b.md'], selection_kinds: ['folder', 'instruction'] })
    fireEvent.click(more('b.md'))
    expect(menuBox()).not.toBeNull()
    expect(actions.select).toHaveBeenCalledTimes(1)
  })

  it('a Ctrl or Shift click beside the button, inside its cell, is a click on the row', async () => {
    const { actions } = renderPane({ selection: ['m/sub', 'm/skill'], selection_kinds: ['folder', 'skill'] })
    await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
    const cell = more('b.md').closest('[role="gridcell"]')!
    fireEvent.click(cell, { ctrlKey: true })
    expect(actions.select.mock.calls.map(([paths]) => paths)).toEqual([['m/sub', 'm/skill', 'm/b.md']])
    actions.select.mockClear()
    fireEvent.click(rowOf('m/sub'))
    fireEvent.click(cell, { shiftKey: true })
    expect(actions.select).toHaveBeenCalledTimes(2)
    const range = actions.select.mock.calls[1][0]
    expect(range.length).toBeGreaterThan(2)
    expect(range).toEqual(expect.arrayContaining(['m/sub', 'm/b.md']))
    expect(menuBox()).toBeNull()
  })

  it('the list keeps the keyboard focus: the button is no tab stop, and Esc in its menu gives the focus back to the list', async () => {
    renderPane()
    await waitFor(() => expect(rowOf('m/sub')).toBeTruthy())
    expect(more('sub').tabIndex).toBe(-1)
    more('sub').focus()
    fireEvent.click(more('sub'))
    await waitFor(() => expect(document.activeElement).toBe(menuBox()))
    fireEvent.keyDown(menuBox()!, { key: 'Escape' })
    expect(menuBox()).toBeNull()
    expect(document.activeElement).toBe(body())
    expect(rowOf('m/sub').hasAttribute('data-focused')).toBe(true)
  })
})

describe('LibraryListPane — the menus by keyboard (PRD R50)', () => {
  const menuBox = () => document.querySelector<HTMLElement>('[role="menu"]')!

  it("the Menu key or Shift+F10 opens the focused row's menu under the row; Esc closes it and the focus goes back to the list", async () => {
    const { actions } = renderPane()
    await waitFor(() => expect(rowOf('m/sub')).toBeTruthy())
    // A right-click makes the row the focused one; its menu is closed again.
    fireEvent.contextMenu(rowOf('m/sub'), { clientX: 30, clientY: 66 })
    fireEvent.mouseDown(document.body)
    vi.spyOn(rowOf('m/sub'), 'getBoundingClientRect').mockReturnValue(new DOMRect(30, 44, 200, 22))
    body().focus()
    fireEvent.keyDown(body(), { key: 'F10' })
    expect(menuBox()).toBeNull()
    fireEvent.keyDown(body(), { key: 'F10', shiftKey: true })
    expect(menuItem('open')).toBeTruthy()
    expect(menuItem('refresh')).toBeTruthy()
    // Under the row (bottom 66), at its left edge.
    expect(menuBox().style.left).toBe('30px')
    expect(parseFloat(menuBox().style.top)).toBeGreaterThanOrEqual(66)
    expect(slotMenu).not.toHaveBeenCalled()
    await waitFor(() => expect(document.activeElement).toBe(menuBox()))
    fireEvent.keyDown(menuBox(), { key: 'Escape' })
    expect(menuBox()).toBeNull()
    expect(document.activeElement).toBe(body())
    fireEvent.keyDown(body(), { key: 'ContextMenu' })
    fireEvent.click(menuItem('open'))
    expect(actions.navigate).toHaveBeenCalledWith('m/sub')
  })

  it('a row with no room below gets its keyboard menu above it, clear of the row', async () => {
    renderPane()
    await waitFor(() => expect(rowOf('m/sub')).toBeTruthy())
    fireEvent.click(rowOf('m/sub'))
    const bottom = window.innerHeight
    const rects = vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
      if (this.getAttribute('role') === 'menu') return new DOMRect(0, 0, 150, 100)
      return this.dataset.libraryListRow === 'm/sub' ? new DOMRect(30, bottom - 30, 200, 22) : new DOMRect(0, 0, 300, bottom)
    })
    body().focus()
    fireEvent.keyDown(body(), { key: 'F10', shiftKey: true })
    expect(menuItem('open')).toBeTruthy()
    expect(parseFloat(menuBox().style.top) + 100).toBeLessThanOrEqual(bottom - 30)
    rects.mockRestore()
  })

  it("with no focused row the key opens the empty space's menu", async () => {
    renderPane()
    await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
    body().focus()
    fireEvent.keyDown(body(), { key: 'ContextMenu' })
    expect(document.querySelector('[data-library-list-menu-container="new"]')).toBeTruthy()
    expect(menuItem('refresh')).toBeTruthy()
    expect(menuItem('open')).toBeNull()
  })
})

describe('LibraryListPane — the indexing cue and the history keys', () => {
  it('"Indexing…" shows only once a read has been pending for the delay, and goes with the answer', async () => {
    vi.useFakeTimers()
    let answerRead: (ok: LibraryListOk) => void = () => {}
    listAnswer = () => new Promise(resolve => (answerRead = resolve))
    renderPane()
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0)
    })
    expect(listCalls()).toHaveLength(1)
    await act(async () => {
      await vi.advanceTimersByTimeAsync(INDEXING_CUE_DELAY_MS - 1)
    })
    expect(screen.queryByText('Indexing…')).toBeNull()
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1)
    })
    expect(screen.getByText('Indexing…')).toBeTruthy()
    await act(async () => {
      answerRead(answer([row('m/b.md', 'Instruction')]))
      await vi.advanceTimersByTimeAsync(0)
    })
    expect(screen.queryByText('Indexing…')).toBeNull()
    expect(rowPaths()).toEqual(['m/b.md'])
  })

  it('registers the back / forward commands the Alt+← → rows run', async () => {
    expect(getCommand(LIBRARY_COMMANDS.back)).toBeUndefined()
    renderPane()
    expect(getCommand(LIBRARY_COMMANDS.back)).toBeDefined()
    expect(getCommand(LIBRARY_COMMANDS.forward)).toBeDefined()
  })
})

describe('LibraryListPane — review round 1', () => {
  const madeListing = (made: () => Row[]) => {
    daemon.busCommand.mockImplementation(async (name, args) => {
      if (name === 'library.list') return listAnswer(args as Parameters<typeof listAnswer>[0])
      if (name === 'library.newFile') return { path: `${(args as { folder: string }).folder}/${(args as { name: string }).name}` }
      if (name === 'library.newFolder') return { path: `${(args as { parent: string }).parent}/${(args as { name: string }).name}` }
      if (name === 'library.rename') return renamedAs(args)
      return {}
    })
    return made
  }

  it("a right-click on the list's empty space opens only the list's menu, not the slot's", async () => {
    renderPane()
    await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
    fireEvent.contextMenu(body())
    expect(menuItem('refresh')).toBeTruthy()
    expect(slotMenu).not.toHaveBeenCalled()
    fireEvent.mouseDown(document.body)
    fireEvent.contextMenu(rowOf('m/b.md'))
    expect(slotMenu).not.toHaveBeenCalled()
  })

  it('a folder row\'s New makes the item inside that folder and goes there; a file row\'s makes it here; a mount row has none', async () => {
    madeListing(() => [])
    const { actions, rerender } = renderPane()
    await waitFor(() => expect(rowOf('m/sub')).toBeTruthy())
    fireEvent.contextMenu(rowOf('m/b.md'))
    fireEvent.mouseEnter(document.querySelector('[data-library-list-menu-container="new"]')!)
    fireEvent.click(menuItem('settings'))
    await waitFor(() =>
      expect(daemon.busCommand).toHaveBeenCalledWith('library.newFile', { folder: 'm', name: 'New settings.yaml', kind: 'Settings', root_generation: 1n }),
    )
    fireEvent.keyDown(await screen.findByRole('textbox', { name: 'Name' }), { key: 'Escape' })
    fireEvent.contextMenu(rowOf('m/sub'))
    fireEvent.mouseEnter(document.querySelector('[data-library-list-menu-container="new"]')!)
    fireEvent.click(menuItem('markdown'))
    await waitFor(() => expect(actions.navigate).toHaveBeenCalledWith('m/sub'))
    expect(daemon.busCommand).toHaveBeenCalledWith('library.newFile', { folder: 'm/sub', name: 'New markdown.md', kind: 'Markdown', root_generation: 1n })
    await waitFor(() => expect(actions.select).toHaveBeenLastCalledWith(['m/sub/New markdown.md'], ['instruction']))
    // The shell's notice brings the folder: the made item is drawn there with its name field, before the list answers with it.
    listAnswer = async () => answer([])
    rerender({ folder: 'm/sub' })
    expect(await screen.findByRole('textbox', { name: 'Name' })).toBeTruthy()
    expect(rowOf('m/sub/New markdown.md')).toBeTruthy()

    listAnswer = async () => answer([], [{ path: 'm', name: 'm', state: 'ok' }])
    rerender({ folder: null })
    await waitFor(() => expect(rowOf('m')).toBeTruthy())
    fireEvent.contextMenu(rowOf('m'))
    expect(document.querySelector('[data-library-list-menu-container="new"]')).toBeNull()
    expect(menuItem('open')).toBeTruthy()
  })

  it("a skill folder row's New has hooks.json disabled (refused beside SKILL.md)", async () => {
    renderPane()
    await waitFor(() => expect(rowOf('m/skill')).toBeTruthy())
    fireEvent.contextMenu(rowOf('m/skill'))
    fireEvent.mouseEnter(document.querySelector('[data-library-list-menu-container="new"]')!)
    expect(menuItem('hooks').getAttribute('aria-disabled')).toBe('true')
    expect(menuItem('markdown').getAttribute('aria-disabled')).toBeNull()
  })

  it('an item the filter leaves out stays drawn with its name field until the edit ends, then the filter applies', async () => {
    madeListing(() => [])
    listAnswer = async () => answer([row('m/a.yaml', 'Preset')])
    renderPane({ filter: ['preset'] })
    await waitFor(() => expect(rowOf('m/a.yaml')).toBeTruthy())
    fireEvent.contextMenu(body())
    fireEvent.mouseEnter(document.querySelector('[data-library-list-menu-container="new"]')!)
    fireEvent.click(menuItem('markdown'))
    const field = await screen.findByRole('textbox', { name: 'Name' })
    expect(rowOf('m/New markdown.md')).toBeTruthy()
    fireEvent.change(field, { target: { value: 'rules.md' } })
    fireEvent.keyDown(field, { key: 'Enter' })
    await waitFor(() => expect(daemon.busCommand).toHaveBeenCalledWith('library.rename', { path: 'm/New markdown.md', name: 'rules.md', root_generation: 1n }))
    expect(rowOf('m/New markdown.md')).toBeUndefined()
    expect(rowPaths()).toEqual(['m/a.yaml'])
  })

  it("a long press in the name field keeps the system's paste menu; with a mouse the row's menu opens there", async () => {
    madeListing(() => [])
    renderPane()
    await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
    fireEvent.contextMenu(body())
    fireEvent.mouseEnter(document.querySelector('[data-library-list-menu-container="new"]')!)
    fireEvent.click(menuItem('markdown'))
    const field = await screen.findByRole('textbox', { name: 'Name' })
    try {
      mainPointer('finger')
      expect(longPress(field).defaultPrevented).toBe(false)
      expect(letGoOfHandle(field).defaultPrevented).toBe(false)
      expect(screen.queryByRole('menu')).toBeNull()
      expect(slotMenu).not.toHaveBeenCalled()
      mainPointer('mouse')
      expect(longPress(field).defaultPrevented).toBe(true)
      expect(screen.queryByRole('menu')).not.toBeNull()
    } finally {
      vi.unstubAllGlobals()
    }
  })

  it('an item made past the drawn window is scrolled to, so its name field shows', async () => {
    const scrollTo = vi.fn(function (this: HTMLElement, options: ScrollToOptions) {
      Object.defineProperty(this, 'scrollTop', { configurable: true, value: options.top ?? 0 })
      this.dispatchEvent(new Event('scroll'))
    })
    const had = Object.getOwnPropertyDescriptor(HTMLElement.prototype, 'scrollTo')
    Object.defineProperty(HTMLElement.prototype, 'scrollTo', { configurable: true, value: scrollTo })
    // The virtual window clamps a scroll to the content's height, which jsdom reports as 0.
    Object.defineProperty(HTMLElement.prototype, 'scrollHeight', { configurable: true, get: () => 100_000 })
    try {
      madeListing(() => [])
      const many = Array.from({ length: 80 }, (_, i) => row(`m/a${String(i).padStart(2, '0')}.md`, 'Instruction'))
      listAnswer = async () => answer(many)
      renderPane()
      await waitFor(() => expect(rowOf('m/a00.md')).toBeTruthy())
      expect(rowOf('m/a79.md')).toBeUndefined()
      fireEvent.contextMenu(body())
      fireEvent.mouseEnter(document.querySelector('[data-library-list-menu-container="new"]')!)
      fireEvent.click(menuItem('markdown'))
      expect(await screen.findByRole('textbox', { name: 'Name' })).toBeTruthy()
      expect(scrollTo).toHaveBeenCalled()
      expect(rowOf('m/New markdown.md')).toBeTruthy()
    } finally {
      if (had) Object.defineProperty(HTMLElement.prototype, 'scrollTo', had)
      else delete (HTMLElement.prototype as { scrollTo?: unknown }).scrollTo
      delete (HTMLElement.prototype as { scrollHeight?: unknown }).scrollHeight
    }
  })

  it('two quick Ctrl-clicks before any notice both count', async () => {
    const { actions } = renderPane()
    await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
    fireEvent.click(rowOf('m/a.yaml'), { ctrlKey: true })
    fireEvent.click(rowOf('m/b.md'), { ctrlKey: true })
    expect(actions.select).toHaveBeenLastCalledWith(['m/a.yaml', 'm/b.md'], ['preset', 'instruction'])
  })

  it("the selection's kinds cover rows no longer drawn — a search hit, and a selection from before (the shell's kinds)", async () => {
    listAnswer = async args =>
      args.query ? answer([row('m/sub/x.yaml', 'Preset')]) : answer([row('m/b.md', 'Instruction')], [{ path: 'm/sub', name: 'sub' }])
    const { actions } = renderPane({ selection: ['old/s'], selection_kinds: ['skill'] })
    fireEvent.change(screen.getByRole('searchbox', { name: 'Search' }), { target: { value: 'x' } })
    await waitFor(() => expect(rowOf('m/sub/x.yaml')).toBeTruthy())
    fireEvent.click(rowOf('m/sub/x.yaml'))
    expect(actions.select).toHaveBeenLastCalledWith(['m/sub/x.yaml'], ['preset'])
    fireEvent.keyDown(screen.getByRole('searchbox', { name: 'Search' }), { key: 'Escape' })
    await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
    fireEvent.click(rowOf('m/b.md'), { ctrlKey: true })
    expect(actions.select).toHaveBeenLastCalledWith(['m/sub/x.yaml', 'm/b.md'], ['preset', 'instruction'])
  })

  it("a path never drawn here brings the shell's selection kinds", async () => {
    const { actions } = renderPane({ selection: ['old/s'], selection_kinds: ['skill'] })
    await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
    fireEvent.click(rowOf('m/b.md'), { ctrlKey: true })
    expect(actions.select).toHaveBeenLastCalledWith(['old/s', 'm/b.md'], ['instruction', 'skill'])
  })

  it('a hit matched only by its description has the match marked there', async () => {
    listAnswer = async args => answer(args.query ? [row('m/z.md', 'Instruction', { description: 'Deploy rules' })] : [])
    renderPane()
    fireEvent.change(screen.getByRole('searchbox', { name: 'Search' }), { target: { value: 'deploy' } })
    await waitFor(() => expect(rowOf('m/z.md')).toBeTruthy())
    expect([...rowOf('m/z.md').querySelectorAll('mark')].map(m => m.textContent)).toEqual(['Deploy'])
  })

  describe('keys', () => {
    let dispose: (() => void) | null = null
    afterEach(() => {
      dispose?.()
      dispose = null
    })

    it('↓ ↑ move the focused row and select it; Shift extends; Home / End; Ctrl+A selects all', async () => {
      const { actions } = renderPane()
      await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
      body().focus()
      fireEvent.keyDown(body(), { key: 'ArrowDown' })
      expect(actions.select).toHaveBeenLastCalledWith(['m/skill'], ['skill'])
      fireEvent.keyDown(body(), { key: 'ArrowDown' })
      expect(actions.select).toHaveBeenLastCalledWith(['m/sub'], ['folder'])
      expect(rowOf('m/sub').hasAttribute('data-focused')).toBe(true)
      fireEvent.keyDown(body(), { key: 'ArrowDown', shiftKey: true })
      expect(actions.select).toHaveBeenLastCalledWith(['m/sub', 'm/a.yaml'], ['folder', 'preset'])
      fireEvent.keyDown(body(), { key: 'ArrowUp' })
      expect(actions.select).toHaveBeenLastCalledWith(['m/sub'], ['folder'])
      fireEvent.keyDown(body(), { key: 'End' })
      expect(actions.select).toHaveBeenLastCalledWith(['m/b.md'], ['instruction'])
      fireEvent.keyDown(body(), { key: 'Home' })
      expect(actions.select).toHaveBeenLastCalledWith(['m/skill'], ['skill'])
      expect(fireEvent.keyDown(body(), { key: 'a', ctrlKey: true })).toBe(false)
      expect(actions.select).toHaveBeenLastCalledWith(['m/skill', 'm/sub', 'm/a.yaml', 'm/b.md'], ['skill', 'folder', 'preset', 'instruction'])
    })

    it('Enter opens the focused row; Backspace and Alt+↑ go to the parent folder, not above the top', async () => {
      const { actions, rerender } = renderPane({ folder: 'm/sub' })
      await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
      fireEvent.keyDown(body(), { key: 'ArrowDown' })
      fireEvent.keyDown(body(), { key: 'Enter' })
      expect(actions.navigate).toHaveBeenLastCalledWith('m/skill')
      fireEvent.keyDown(body(), { key: 'Backspace' })
      expect(actions.navigate).toHaveBeenLastCalledWith('m')
      rerender({ folder: 'm' })
      fireEvent.keyDown(body(), { key: 'ArrowUp', altKey: true })
      expect(actions.navigate).toHaveBeenLastCalledWith(null)
      rerender({ folder: null })
      const calls = actions.navigate.mock.calls.length
      fireEvent.keyDown(body(), { key: 'Backspace' })
      expect(actions.navigate.mock.calls.length).toBe(calls)
    })

    it('keys typed in the name field stay there', async () => {
      madeListing(() => [])
      const { actions } = renderPane()
      await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
      fireEvent.contextMenu(body())
      fireEvent.mouseEnter(document.querySelector('[data-library-list-menu-container="new"]')!)
      fireEvent.click(menuItem('folder'))
      const field = await screen.findByRole('textbox', { name: 'Name' })
      const before = actions.navigate.mock.calls.length
      expect(fireEvent.keyDown(field, { key: 'Backspace' })).toBe(true)
      expect(fireEvent.keyDown(field, { key: 'Home' })).toBe(true)
      expect(actions.navigate.mock.calls.length).toBe(before)
    })

    it('F5 anywhere in the slot refreshes the folder; Ctrl+F focuses the search box — both keep the webview from acting', async () => {
      dispose = installKeybindings()
      renderPane()
      await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
      body().focus()
      expect(fireEvent.keyDown(body(), { key: 'F5' })).toBe(false)
      await waitFor(() => expect(daemon.busCommand).toHaveBeenCalledWith('library.refresh', { folder: 'm' }))
      expect(fireEvent.keyDown(body(), { key: 'f', ctrlKey: true })).toBe(false)
      expect(document.activeElement).toBe(screen.getByRole('searchbox', { name: 'Search' }))
    })

    it('each new action notice — the same failure twice too — is revealed in the notice box (in jsdom it sits at the top: scrollTop 0), and the focus stays where it was', async () => {
      dispose = installKeybindings()
      listAnswer = async () => answer([], [], [{ mount: 'team', state: 'missing', why: 'C:/gone' }, { mount: 'other', state: 'missing', why: 'C:/other' }])
      renderPane({ folder: null })
      fireEvent.change(screen.getByRole('searchbox', { name: 'Search' }), { target: { value: 'x' } })
      const box = (await screen.findByText('team was not searched (missing)')).closest('[data-library-list-notices]') as HTMLElement
      daemon.busCommand.mockImplementation(async (name, args) => {
        if (name === 'library.list') return listAnswer(args as Parameters<typeof listAnswer>[0])
        if (name === 'library.refresh') throw new BusCommandError({ code: 'INTERNAL', message: 'scan lock poisoned', args: { code: 'internal' } })
        return {}
      })
      const refreshes = () => daemon.busCommand.mock.calls.filter(([n]) => n === 'library.refresh').length
      body().focus()
      for (const round of [1, 2]) {
        box.scrollTop = 40
        fireEvent.keyDown(body(), { key: 'F5' })
        await waitFor(() => expect(refreshes()).toBe(round))
        await waitFor(() => expect(box.scrollTop).toBe(0))
        expect(document.activeElement).toBe(body())
      }
      expect(screen.getAllByRole('alert')).toHaveLength(1)
    })

    it('each new read failure — the same text twice too — is revealed in the notice box (in jsdom it sits at the top: scrollTop 0), and the focus stays where it was', async () => {
      dispose = installKeybindings()
      listAnswer = async () => answer([], [], [{ mount: 'team', state: 'missing', why: 'C:/gone' }, { mount: 'other', state: 'missing', why: 'C:/other' }])
      renderPane({ folder: null })
      fireEvent.change(screen.getByRole('searchbox', { name: 'Search' }), { target: { value: 'x' } })
      const box = (await screen.findByText('team was not searched (missing)')).closest('[data-library-list-notices]') as HTMLElement
      // That line can be drawn from the kept answer of the unsearched folder before the search's own read is sent (a passive
      //   effect): wait for it, so the only read the F5 below starts is its re-read.
      await waitFor(() => expect(listCalls()).toContainEqual({ folder: null, query: 'x', kinds: null }))
      // The refresh succeeds (no notice); the re-read after it is refused.
      listAnswer = async () => {
        throw new BusCommandError({ code: 'CONFLICT', message: 'mount m cannot be read', args: { code: 'library-unavailable' } })
      }
      const reads = () => daemon.busCommand.mock.calls.filter(([n]) => n === 'library.list').length
      body().focus()
      for (let i = 0; i < 2; i++) {
        const before = reads()
        box.scrollTop = 40
        fireEvent.keyDown(body(), { key: 'F5' })
        await waitFor(() => expect(reads()).toBe(before + 1))
        await screen.findByText('The folder could not be listed: CONFLICT: mount m cannot be read')
        await waitFor(() => expect(box.scrollTop).toBe(0))
        expect(document.activeElement).toBe(body())
        expect(screen.queryByRole('alert')).toBeNull()
      }
    })

    it('a new read failure below a long notice is revealed: the box scrolls to show that line (scrollTop from its offsets), the focus stays', async () => {
      dispose = installKeybindings()
      // Laid out by hand (jsdom lays nothing out): the box shows 60 px; the notice fills 0–80, the read failure 84–104.
      const box = () => document.querySelector('[data-library-list-notices]')
      const top = vi.spyOn(HTMLElement.prototype, 'offsetTop', 'get').mockImplementation(function (this: HTMLElement) {
        return this.hasAttribute('data-library-list-read-failure') ? 84 : 0
      })
      const height = vi.spyOn(HTMLElement.prototype, 'offsetHeight', 'get').mockImplementation(function (this: HTMLElement) {
        if (this.hasAttribute('data-library-list-notice')) return 80
        return this.hasAttribute('data-library-list-read-failure') ? 20 : 0
      })
      const client = vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockImplementation(function (this: HTMLElement) {
        return this === box() ? 60 : 600
      })
      try {
        renderPane()
        await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
        body().focus()
        daemon.busCommand.mockImplementation(async (name, args) => {
          if (name === 'library.list') return listAnswer(args as Parameters<typeof listAnswer>[0])
          if (name === 'library.refresh') throw new BusCommandError({ code: 'INTERNAL', message: 'x'.repeat(400), args: { code: 'internal' } })
          return {}
        })
        fireEvent.keyDown(body(), { key: 'F5' })
        await screen.findByRole('alert')
        const notices = box() as HTMLElement
        expect(notices.scrollTop).toBe(0)
        // Now the refresh succeeds and the re-read after it is refused; the long notice stays.
        daemon.busCommand.mockImplementation(async (name, args) => {
          if (name === 'library.list') return listAnswer(args as Parameters<typeof listAnswer>[0])
          if (name === 'library.refresh') return { changed: 0, problems: [], no_kind: [], skipped_links: [], errors: [] }
          return {}
        })
        listAnswer = async () => {
          throw new BusCommandError({ code: 'CONFLICT', message: 'mount m cannot be read', args: { code: 'library-unavailable' } })
        }
        fireEvent.keyDown(body(), { key: 'F5' })
        await screen.findByText('The folder could not be listed: CONFLICT: mount m cannot be read')
        // Its bottom (104) at the box's bottom: 104 − 60.
        await waitFor(() => expect(notices.scrollTop).toBe(44))
        expect(screen.getByRole('alert')).toBeTruthy()
        expect(document.activeElement).toBe(body())
      } finally {
        top.mockRestore()
        height.mockRestore()
        client.mockRestore()
      }
    })
  })

  it('the cue also follows the folders read — a pending catalog read past the delay shows it', async () => {
    vi.useFakeTimers()
    daemon.busCommand.mockImplementation(async (name, args) => {
      if (name === 'library.list') return listAnswer(args as Parameters<typeof listAnswer>[0])
      if (name === 'library.folders') return new Promise(() => {})
      return {}
    })
    renderPane()
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0)
    })
    expect(rowPaths().length).toBeGreaterThan(0)
    expect(daemon.busCommand.mock.calls.some(([n]) => n === 'library.folders')).toBe(true)
    await act(async () => {
      await vi.advanceTimersByTimeAsync(INDEXING_CUE_DELAY_MS)
    })
    expect(screen.getByText('Indexing…')).toBeTruthy()
  })

  it('typing sends one search once it settles, and the folder stays drawn while the hits load', async () => {
    vi.useFakeTimers()
    let answerSearch: (ok: LibraryListOk) => void = () => {}
    listAnswer = args =>
      args.query ? new Promise(resolve => (answerSearch = resolve)) : Promise.resolve(answer([row('m/b.md', 'Instruction')]))
    renderPane()
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0)
    })
    const box = screen.getByRole('searchbox', { name: 'Search' })
    fireEvent.change(box, { target: { value: 'a' } })
    await act(async () => {
      await vi.advanceTimersByTimeAsync(SEARCH_DELAY_MS - 1)
    })
    fireEvent.change(box, { target: { value: 'ab' } })
    await act(async () => {
      await vi.advanceTimersByTimeAsync(SEARCH_DELAY_MS)
    })
    expect(listCalls().filter(a => (a as { query: string | null }).query !== null)).toEqual([{ folder: 'm', query: 'ab', kinds: null }])
    expect(rowPaths()).toEqual(['m/b.md'])
    await act(async () => {
      answerSearch(answer([row('m/abc.md', 'Instruction')]))
      await vi.advanceTimersByTimeAsync(0)
    })
    expect(rowPaths()).toEqual(['m/abc.md'])
  })
})

describe('LibraryListPane — review round 2', () => {
  const answering = (extra: (name: string, args: Record<string, unknown>) => unknown) => {
    daemon.busCommand.mockImplementation(async (name, args) => {
      if (name === 'library.list') return listAnswer(args as Parameters<typeof listAnswer>[0])
      const a = args as Record<string, unknown>
      const answer = extra(name, a)
      if (answer !== undefined) return answer
      if (name === 'library.newFile') return { path: `${a.folder}/${a.name}` }
      if (name === 'library.newFolder') return { path: `${a.parent}/${a.name}` }
      if (name === 'library.rename') return renamedAs(a)
      return {}
    })
  }
  const newFrom = (target: HTMLElement, id: string) => {
    fireEvent.contextMenu(target)
    fireEvent.mouseEnter(document.querySelector('[data-library-list-menu-container="new"]')!)
    fireEvent.click(menuItem(id))
  }

  describe('F5 and Ctrl+F in a text field of the list', () => {
    let dispose: (() => void) | null = null
    afterEach(() => {
      dispose?.()
      dispose = null
    })

    it('F5 in the search box refreshes (no webview reload); Ctrl+F in the name field goes to the search box', async () => {
      answering(() => undefined)
      dispose = installKeybindings()
      renderPane()
      await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
      const box = screen.getByRole('searchbox', { name: 'Search' })
      box.focus()
      expect(fireEvent.keyDown(box, { key: 'F5' })).toBe(false)
      await waitFor(() => expect(daemon.busCommand).toHaveBeenCalledWith('library.refresh', { folder: 'm' }))
      newFrom(body(), 'folder')
      const field = await screen.findByRole('textbox', { name: 'Name' })
      field.focus()
      expect(fireEvent.keyDown(field, { key: 'F5' })).toBe(false)
      expect(fireEvent.keyDown(field, { key: 'f', ctrlKey: true })).toBe(false)
      expect(document.activeElement).toBe(box)
    })
  })

  it('Enter on a Location button is the button\'s own — the list does not open its focused row', async () => {
    listAnswer = async args => answer(args.query ? [row('m/sub/x.md', 'Instruction')] : [row('m/b.md', 'Instruction')])
    const { actions } = renderPane()
    fireEvent.change(screen.getByRole('searchbox', { name: 'Search' }), { target: { value: 'x' } })
    await waitFor(() => expect(rowOf('m/sub/x.md')).toBeTruthy())
    fireEvent.click(rowOf('m/sub/x.md'))
    const location = screen.getByRole('button', { name: 'm/sub' })
    location.focus()
    expect(fireEvent.keyDown(location, { key: 'Enter' })).toBe(true)
    expect(shell.invoke).not.toHaveBeenCalled()
    expect(actions.navigate).not.toHaveBeenCalled()
  })

  it('a New answered after the list moved elsewhere only leaves the item — no move back, no name field', async () => {
    let finish: (ok: { path: string }) => void = () => {}
    answering(name => (name === 'library.newFile' ? new Promise(resolve => (finish = resolve)) : undefined))
    const { actions, rerender } = renderPane()
    await waitFor(() => expect(rowOf('m/sub')).toBeTruthy())
    newFrom(rowOf('m/sub'), 'markdown')
    await waitFor(() => expect(daemon.busCommand.mock.calls.some(([n]) => n === 'library.newFile')).toBe(true))
    rerender({ folder: 'elsewhere' })
    await act(async () => {
      finish({ path: 'm/sub/New markdown.md' })
    })
    expect(actions.navigate).not.toHaveBeenCalled()
    expect(actions.select.mock.calls.some(([paths]) => paths.includes('m/sub/New markdown.md'))).toBe(false)
    expect(screen.queryByRole('textbox', { name: 'Name' })).toBeNull()
  })

  it('a rename that got no answer keeps the field with what was typed and says the name may have been changed', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    answering(name => {
      if (name === 'library.rename') throw new OutcomeUnknownError('connection lost')
      return undefined
    })
    renderPane()
    await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
    newFrom(body(), 'preset')
    const field = await screen.findByRole('textbox', { name: 'Name' })
    fireEvent.change(field, { target: { value: 'team.yaml' } })
    fireEvent.keyDown(field, { key: 'Enter' })
    expect((await screen.findByRole('alert')).textContent).toBe('Engram did not answer in time. The name may have been changed.')
    expect((screen.getByRole('textbox', { name: 'Name' }) as HTMLInputElement).value).toBe('team.yaml')
  })

  it('the rename after New carries the generation the item was made under; a refusal shows in the field with what was typed', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    answering(name => {
      if (name === 'library.rename') {
        throw new BusCommandError({ code: 'CONFLICT', message: 'mounts changed', args: { code: 'root-generation-stale' } })
      }
      return undefined
    })
    renderPane()
    await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
    newFrom(body(), 'preset')
    await waitFor(() =>
      expect(daemon.busCommand).toHaveBeenCalledWith('library.newFile', { folder: 'm', name: 'New preset.yaml', kind: 'Preset', root_generation: 1n }),
    )
    const field = await screen.findByRole('textbox', { name: 'Name' })
    fireEvent.change(field, { target: { value: 'team.yaml' } })
    fireEvent.keyDown(field, { key: 'Enter' })
    await waitFor(() =>
      expect(daemon.busCommand).toHaveBeenCalledWith('library.rename', { path: 'm/New preset.yaml', name: 'team.yaml', root_generation: 1n }),
    )
    const again = (await screen.findByRole('textbox', { name: 'Name' })) as HTMLInputElement
    expect(again.value).toBe('team.yaml')
    expect(again.getAttribute('aria-invalid')).toBe('true')
    expect(screen.getByRole('alert').textContent).toBe('Could not rename New preset.yaml: CONFLICT: mounts changed')
    fireEvent.keyDown(again, { key: 'Escape' })
    expect(screen.queryByRole('textbox', { name: 'Name' })).toBeNull()
  })

  it('a refused read after New keeps the new row and its field drawn, the reason above', async () => {
    let made = false
    listAnswer = async () => {
      if (made) throw new BusCommandError({ code: 'CONFLICT', message: 'mount m cannot be read', args: { code: 'library-unavailable' } })
      return answer([row('m/b.md', 'Instruction')])
    }
    answering(name => {
      if (name === 'library.newFolder') made = true
      return undefined
    })
    renderPane()
    await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
    newFrom(body(), 'folder')
    expect(await screen.findByText('The folder could not be listed: CONFLICT: mount m cannot be read')).toBeTruthy()
    expect(screen.getByRole('textbox', { name: 'Name' })).toBeTruthy()
    expect(rowPaths()).toEqual(['m/New folder'])
  })

  it('while the next search loads, no "No results" names the new term and no folder line stands in', async () => {
    let answerNext: (ok: LibraryListOk) => void = () => {}
    listAnswer = args => {
      if (args.query === 'zz') return Promise.resolve(answer([]))
      if (args.query) return new Promise(resolve => (answerNext = resolve))
      return Promise.resolve(answer([row('m/b.md', 'Instruction')], [{ path: 'm/sub', name: 'sub' }]))
    }
    renderPane()
    await waitFor(() => expect(rowOf('m/sub')).toBeTruthy())
    const box = screen.getByRole('searchbox', { name: 'Search' })
    fireEvent.change(box, { target: { value: 'q' } })
    await waitFor(() => expect(listCalls()).toContainEqual({ folder: 'm', query: 'q', kinds: null }))
    expect(rowOf('m/sub')).toBeUndefined()
    await act(async () => answerNext(answer([])))
    fireEvent.change(box, { target: { value: 'zz' } })
    expect(await screen.findByText('No results for "zz" in m')).toBeTruthy()
    fireEvent.change(box, { target: { value: 'zzz' } })
    await waitFor(() => expect(listCalls()).toContainEqual({ folder: 'm', query: 'zzz', kinds: null }))
    expect(screen.queryByText(/No results for/)).toBeNull()
    await act(async () => answerNext(answer([])))
    expect(await screen.findByText('No results for "zzz" in m')).toBeTruthy()
  })
})

describe('LibraryListPane — "Show in reference graph" (OD6 · Q10 · Q11)', () => {
  /** The open menu's top rows in order, `|` for a separator. */
  const menuShape = () => {
    const menu = document.querySelector('[role="menu"]')!
    return [...menu.children].flatMap(child => {
      const id = child
        .querySelector('[data-library-list-menu-item], [data-library-list-menu-container]')!
        .getAttribute(child.querySelector('[data-library-list-menu-container]') ? 'data-library-list-menu-container' : 'data-library-list-menu-item')
      return child.querySelector(':scope > [role="separator"]') ? ['|', id] : [id]
    })
  }

  beforeEach(() => {
    graph.show.mockReset()
    graph.show.mockImplementation(async () => {})
  })

  it('an item row has it in its own group directly before Refresh; a folder row has none', async () => {
    renderPane()
    await waitFor(() => expect(rowOf('m/sub')).toBeTruthy())
    fireEvent.contextMenu(rowOf('m/b.md'))
    expect(menuShape()).toEqual(['open', 'new', '|', 'show-in-graph', '|', 'refresh'])
    expect(menuItem('show-in-graph').textContent).toBe('Show in reference graph')
    fireEvent.mouseDown(document.body)
    fireEvent.contextMenu(rowOf('m/skill'))
    expect(menuShape()).toEqual(['open', 'new', '|', 'show-in-graph', '|', 'refresh'])
    fireEvent.mouseDown(document.body)
    fireEvent.contextMenu(rowOf('m/a.yaml'))
    expect(menuShape()).toEqual(['new', '|', 'show-in-graph', '|', 'refresh'])
    fireEvent.mouseDown(document.body)
    fireEvent.contextMenu(rowOf('m/sub'))
    expect(menuShape()).toEqual(['open', 'new', '|', 'refresh'])
  })

  it('it shows the row in the reference graph; a failure shows in the dismissable line', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    renderPane()
    await waitFor(() => expect(rowOf('m/skill')).toBeTruthy())
    fireEvent.contextMenu(rowOf('m/skill'))
    fireEvent.click(menuItem('show-in-graph'))
    expect(graph.show).toHaveBeenCalledWith({ item: 'm/skill' })

    graph.show.mockRejectedValue(new Error('NOT_FOUND gone'))
    fireEvent.contextMenu(rowOf('m/b.md'))
    fireEvent.click(menuItem('show-in-graph'))
    await waitFor(() => expect(screen.getByRole('alert').textContent).toContain('b.md could not be shown in the reference graph: NOT_FOUND gone'))

    graph.show.mockRejectedValue(new CommandFailure('NOT_FOUND', 'item not in graph'))
    fireEvent.contextMenu(rowOf('m/a.yaml'))
    fireEvent.click(menuItem('show-in-graph'))
    await waitFor(() => expect(screen.getByRole('alert').textContent).toBe('Not in the reference graph'))
  })

  it('a search hit carries it too', async () => {
    listAnswer = async args =>
      args.query ? answer([row('m/sub/Abc.md', 'Instruction')]) : answer([row('m/b.md', 'Instruction')], [{ path: 'm/sub', name: 'sub' }])
    renderPane()
    fireEvent.change(screen.getByRole('searchbox', { name: 'Search' }), { target: { value: 'ab' } })
    await waitFor(() => expect(rowPaths()).toEqual(['m/sub/Abc.md']))
    fireEvent.contextMenu(rowOf('m/sub/Abc.md'))
    expect(menuShape()).toEqual(['open', '|', 'show-in-graph', '|', 'refresh'])
  })
})

describe('LibraryListPane — the pending New (T-238 (6))', () => {
  /** Answers the bus like the daemon; `hold` names the writes that wait for the test to settle them. */
  function daemonHolding(hold: Partial<Record<string, (args: Record<string, unknown>) => Promise<unknown>>>, status = STATUS) {
    daemon.busCommand.mockImplementation(async (name, args) => {
      const a = args as Record<string, unknown>
      const held = hold[name]
      if (held) return held(a)
      if (name === 'library.list') return listAnswer(args as Parameters<typeof listAnswer>[0])
      if (name === 'library.status') return status
      if (name === 'library.newFile') return { path: `${a.folder}/${a.name}` }
      if (name === 'library.newFolder') return { path: `${a.parent}/${a.name}` }
      if (name === 'library.rename') return renamedAs(a)
      return {}
    })
  }
  /** A promise the test settles: `settle.ok(value)` / `settle.no(error)`. */
  function gate<T>() {
    const settle = { ok: (_v: T) => {}, no: (_e: unknown) => {} }
    const promise = new Promise<T>((ok, no) => {
      settle.ok = ok
      settle.no = no
    })
    return { promise, settle }
  }
  const newFrom = (target: HTMLElement, id: string) => {
    fireEvent.contextMenu(target)
    fireEvent.mouseEnter(document.querySelector('[data-library-list-menu-container="new"]')!)
    fireEvent.click(menuItem(id))
  }
  const calls = (name: string) => daemon.busCommand.mock.calls.filter(([n]) => n === name).map(([, a]) => a)
  const selected = (actions: ReturnType<typeof makeActions>, path: string) => actions.select.mock.calls.some(([paths]) => paths.includes(path))
  const refused = () => new BusCommandError({ code: 'INVALID', message: 'bad name', args: { code: 'name-invalid' } })

  it('New before the first status reply reads the status first; the create and the rename both carry that one generation', async () => {
    daemonHolding({}, { ...STATUS, root_generation: 7n })
    const { rerender } = renderPane({}, { data: undefined, error: null, isPending: true, isFetching: true })
    await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
    newFrom(body(), 'markdown')
    const field = await screen.findByRole('textbox', { name: 'Name' })
    expect(calls('library.newFile')).toEqual([{ folder: 'm', name: 'New markdown.md', kind: 'Markdown', root_generation: 7n }])
    // The status read lands now, with a later generation — the rename stays on the one the item was made under.
    rerender({}, { data: { ...STATUS, root_generation: 8n }, error: null, isPending: false, isFetching: false })
    fireEvent.change(field, { target: { value: 'notes.md' } })
    fireEvent.keyDown(field, { key: 'Enter' })
    await waitFor(() => expect(calls('library.rename')).toEqual([{ path: 'm/New markdown.md', name: 'notes.md', root_generation: 7n }]))
  })

  it('a refused status read at New shows its reason and makes nothing', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    daemonHolding({ 'library.status': async () => Promise.reject(new BusCommandError({ code: 'UNAVAILABLE', message: 'no daemon' })) })
    renderPane({}, { data: undefined, error: null, isPending: true, isFetching: true })
    await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
    newFrom(body(), 'markdown')
    expect((await screen.findByRole('alert')).textContent).toContain('no daemon')
    expect(calls('library.newFile')).toEqual([])
  })

  it('navigating away and back while the item is made leaves the item — no name field, no move, no selection', async () => {
    const made = gate<{ path: string }>()
    daemonHolding({ 'library.newFile': () => made.promise })
    const { actions, rerender } = renderPane()
    await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
    newFrom(body(), 'markdown')
    await waitFor(() => expect(calls('library.newFile')).toHaveLength(1))
    rerender({ folder: 'elsewhere' })
    rerender({ folder: 'm' })
    await act(async () => made.settle.ok({ path: 'm/New markdown.md' }))
    expect(screen.queryByRole('textbox', { name: 'Name' })).toBeNull()
    expect(selected(actions, 'm/New markdown.md')).toBe(false)
    expect(actions.navigate).not.toHaveBeenCalled()
  })

  it.each([
    ['a press', () => fireEvent.pointerDown(body())],
    ['a key', () => fireEvent.keyDown(body(), { key: 'ArrowDown' })],
  ])('%s while the item is made is a newer action — the item is left without a name field', async (_what, act2) => {
    const made = gate<{ path: string }>()
    daemonHolding({ 'library.newFile': () => made.promise })
    const { actions } = renderPane()
    await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
    newFrom(body(), 'markdown')
    await waitFor(() => expect(calls('library.newFile')).toHaveLength(1))
    act2()
    await act(async () => made.settle.ok({ path: 'm/New markdown.md' }))
    expect(screen.queryByRole('textbox', { name: 'Name' })).toBeNull()
    expect(selected(actions, 'm/New markdown.md')).toBe(false)
  })

  it('a newer New takes over: exactly one name field, on the newer item, and the older item is left unselected', async () => {
    const firstMade = gate<{ path: string }>()
    daemonHolding({ 'library.newFile': () => firstMade.promise })
    const { actions } = renderPane()
    await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
    newFrom(body(), 'markdown')
    await waitFor(() => expect(calls('library.newFile')).toHaveLength(1))
    newFrom(body(), 'folder')
    await waitFor(() => expect(rowOf('m/New folder')).toBeTruthy())
    await act(async () => firstMade.settle.ok({ path: 'm/New markdown.md' }))
    const fields = screen.getAllByRole('textbox', { name: 'Name' })
    expect(fields).toHaveLength(1)
    expect(rowOf('m/New folder').contains(fields[0])).toBe(true)
    expect(selected(actions, 'm/New markdown.md')).toBe(false)
    expect(actions.select).toHaveBeenLastCalledWith(['m/New folder'], ['folder'])
  })

  describe('an invalid name', () => {
    let dispose: (() => void) | null = null
    afterEach(() => {
      dispose?.()
      dispose = null
    })

    it('then Ctrl+F: the refusal shows in the notice line, no name field comes back, the search box keeps the focus and the typing', async () => {
      vi.spyOn(console, 'error').mockImplementation(() => {})
      const renamed = gate<unknown>()
      daemonHolding({ 'library.rename': () => renamed.promise })
      dispose = installKeybindings()
      renderPane()
      await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
      newFrom(body(), 'folder')
      const field = await screen.findByRole('textbox', { name: 'Name' })
      field.focus()
      fireEvent.change(field, { target: { value: 'bad:name' } })
      fireEvent.keyDown(field, { key: 'f', ctrlKey: true })
      const box = screen.getByRole('searchbox', { name: 'Search' }) as HTMLInputElement
      expect(document.activeElement).toBe(box)
      await waitFor(() => expect(calls('library.rename')).toEqual([{ path: 'm/New folder', name: 'bad:name', root_generation: 1n }]))
      fireEvent.change(box, { target: { value: 'ab' } })
      await act(async () => renamed.settle.no(refused()))
      expect(screen.getByRole('alert').textContent).toContain('Could not rename New folder: INVALID: bad name')
      expect(screen.queryByRole('textbox', { name: 'Name' })).toBeNull()
      expect(document.activeElement).toBe(box)
      expect(box.value).toBe('ab')
    })

    it("then Enter and a press elsewhere before the answer: the refusal shows in the notice line and no name field comes back", async () => {
      vi.spyOn(console, 'error').mockImplementation(() => {})
      const renamed = gate<unknown>()
      daemonHolding({ 'library.rename': () => renamed.promise })
      renderPane()
      await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
      newFrom(body(), 'folder')
      const field = await screen.findByRole('textbox', { name: 'Name' })
      fireEvent.change(field, { target: { value: 'bad:name' } })
      fireEvent.keyDown(field, { key: 'Enter' })
      await waitFor(() => expect(calls('library.rename')).toHaveLength(1))
      fireEvent.pointerDown(rowOf('m/b.md'))
      await act(async () => renamed.settle.no(refused()))
      expect(screen.getByRole('alert').textContent).toContain('Could not rename New folder: INVALID: bad name')
      expect(screen.queryByRole('textbox', { name: 'Name' })).toBeNull()
    })
  })

  it('a rename answered after another row was selected leaves that selection and focus', async () => {
    const renamed = gate<unknown>()
    daemonHolding({ 'library.rename': () => renamed.promise })
    const { actions } = renderPane()
    await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
    newFrom(body(), 'folder')
    const field = await screen.findByRole('textbox', { name: 'Name' })
    field.focus()
    fireEvent.change(field, { target: { value: 'notes' } })
    // Leaving the field for the list keeps what was typed — the rename goes out — and the click selects another row.
    body().focus()
    await waitFor(() => expect(calls('library.rename')).toHaveLength(1))
    fireEvent.click(rowOf('m/b.md'))
    await act(async () => renamed.settle.ok(renameAnswer('m/New folder', 'notes')))
    expect(selected(actions, 'm/notes')).toBe(false)
    expect(actions.select).toHaveBeenLastCalledWith(['m/b.md'], ['instruction'])
    expect(rowOf('m/b.md').hasAttribute('data-focused')).toBe(true)
  })
  it('a rename answered after the pane is gone (the slot showing another number) leaves the selection alone', async () => {
    const renamed = gate<unknown>()
    daemonHolding({ 'library.rename': () => renamed.promise })
    const { actions, unmount } = renderPane()
    await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
    newFrom(body(), 'folder')
    const field = await screen.findByRole('textbox', { name: 'Name' })
    fireEvent.change(field, { target: { value: 'notes' } })
    fireEvent.keyDown(field, { key: 'Enter' })
    await waitFor(() => expect(calls('library.rename')).toHaveLength(1))
    unmount()
    await act(async () => renamed.settle.ok(renameAnswer('m/New folder', 'notes')))
    expect(selected(actions, 'm/notes')).toBe(false)
  })

  it('an action while the first status read is pending ends the New before anything is made', async () => {
    const read = gate<LibraryStatusOk>()
    daemonHolding({ 'library.status': () => read.promise })
    renderPane({}, { data: undefined, error: null, isPending: true, isFetching: true })
    await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
    newFrom(body(), 'markdown')
    await waitFor(() => expect(calls('library.status')).toHaveLength(1))
    fireEvent.pointerDown(body())
    await act(async () => read.settle.ok(STATUS))
    expect(calls('library.newFile')).toEqual([])
    expect(screen.queryByRole('textbox', { name: 'Name' })).toBeNull()
  })

  it("a press after a folder row's New moved the list but before its field is drawn: the field never comes", async () => {
    daemonHolding({})
    const { actions, rerender } = renderPane()
    await waitFor(() => expect(rowOf('m/sub')).toBeTruthy())
    newFrom(rowOf('m/sub'), 'markdown')
    await waitFor(() => expect(actions.select).toHaveBeenCalledWith(['m/sub/New markdown.md'], ['instruction']))
    fireEvent.pointerDown(body())
    listAnswer = async () => answer([])
    rerender({ folder: 'm/sub' })
    await waitFor(() => expect(rowOf('m/sub/New markdown.md')).toBeUndefined())
    expect(screen.queryByRole('textbox', { name: 'Name' })).toBeNull()
    expect(calls('library.rename')).toEqual([])
  })

  describe('a name the daemon refuses in the answer row', () => {
    const taken = { status: 'conflict', code: 'name-exists', args: { path: 'm/notes' } } as const
    const inUse = {
      status: 'failed',
      code: 'library-write-failed',
      args: { path: 'm/New folder', to: 'm/notes', why: 'The process cannot access the file because it is being used by another process.' },
    } as const
    const cases = [
      ['conflict', taken, 'Could not rename New folder: the name notes is already used'],
      ['failed', inUse, 'Could not rename New folder: The process cannot access the file because it is being used by another process.'],
    ] as const
    let drafts: ReturnType<typeof installFakeDraftShell>
    beforeEach(() => {
      vi.spyOn(console, 'error').mockImplementation(() => {})
      drafts = installFakeDraftShell()
    })
    afterEach(() => removeFakeDraftShell())

    /** New ▸ Folder in `m`, listed once made, with `notes` typed in its name field; the rename waits for the test. */
    async function typedNotes(gone = () => false) {
      const renamed = gate<unknown>()
      let made = false
      listAnswer = async () => answer([row('m/b.md', 'Instruction')], made && !gone() ? [{ path: 'm/New folder', name: 'New folder' }] : [])
      daemonHolding({
        'library.rename': () => renamed.promise,
        'library.newFolder': async () => {
          made = true
          return { path: 'm/New folder' }
        },
      })
      const { actions } = renderPane()
      await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
      newFrom(body(), 'folder')
      const field = await screen.findByRole('textbox', { name: 'Name' })
      await waitFor(() => expect(listCalls().length).toBeGreaterThan(1))
      fireEvent.change(field, { target: { value: 'notes' } })
      return { actions, field, renamed }
    }

    it.each(cases)('%s after Enter: the field opens again with the typed name and the reason, nothing is selected, the drafts are left alone', async (_status, refusal, text) => {
      const { actions, field, renamed } = await typedNotes()
      fireEvent.keyDown(field, { key: 'Enter' })
      await waitFor(() => expect(calls('library.rename')).toHaveLength(1))
      expect(screen.queryByRole('textbox', { name: 'Name' })).toBeNull()
      const selects = actions.select.mock.calls.length
      await act(async () => renamed.settle.ok(renameAnswer('m/New folder', 'notes', refusal)))
      const again = screen.getByRole('textbox', { name: 'Name' }) as HTMLInputElement
      expect(rowOf('m/New folder').contains(again)).toBe(true)
      expect(again.value).toBe('notes')
      expect(again.title).toBe(text)
      expect(document.activeElement).toBe(again)
      expect(screen.getAllByRole('alert').map(a => a.textContent)).toEqual([text])
      expect(actions.select).toHaveBeenCalledTimes(selects)
      expect(drafts.callsOf('draft_apply_map')).toEqual([])
    })

    it.each(cases)('%s after a click elsewhere: the reason is in the notice line, no field opens, nothing is selected, the drafts are left alone', async (_status, refusal, text) => {
      const { actions, field, renamed } = await typedNotes()
      fireEvent.blur(field)
      await waitFor(() => expect(calls('library.rename')).toHaveLength(1))
      const selects = actions.select.mock.calls.length
      await act(async () => renamed.settle.ok(renameAnswer('m/New folder', 'notes', refusal)))
      expect(screen.getByRole('alert').textContent).toBe(text)
      expect(screen.getByRole('alert').hasAttribute('data-library-list-notice')).toBe(true)
      expect(screen.queryByRole('textbox', { name: 'Name' })).toBeNull()
      expect(actions.select).toHaveBeenCalledTimes(selects)
      expect(drafts.callsOf('draft_apply_map')).toEqual([])
    })

    it('after Enter with the row gone from the list meanwhile: the reason is in the notice line, no field opens on a row that is not there', async () => {
      let gone = false
      const { actions, field, renamed } = await typedNotes(() => gone)
      fireEvent.keyDown(field, { key: 'Enter' })
      await waitFor(() => expect(calls('library.rename')).toHaveLength(1))
      expect(rowOf('m/New folder')).toBeTruthy()
      gone = true
      await act(async () => invalidateLibrary())
      await waitFor(() => expect(rowOf('m/New folder')).toBeUndefined())
      const selects = actions.select.mock.calls.length
      await act(async () => renamed.settle.ok(renameAnswer('m/New folder', 'notes', { status: 'failed', code: 'not-found', args: { path: 'm/New folder' } })))
      expect(screen.getByRole('alert').textContent).toBe('Could not rename New folder: it is no longer there')
      expect(screen.queryByRole('textbox', { name: 'Name' })).toBeNull()
      expect(rowOf('m/New folder')).toBeUndefined()
      expect(actions.select).toHaveBeenCalledTimes(selects)
    })

    // No gesture opens a name field on a search hit yet: here the New is answered with an item in a subfolder while a search shows it.
    it('after Enter on a search hit from a subfolder of the folder shown: the field opens again on the hit with the typed name and the reason', async () => {
      const made = gate<{ path: string }>()
      const hit = 'm/sub/New markdown.md'
      daemonHolding({
        'library.newFile': () => made.promise,
        'library.rename': async () => renameAnswer(hit, 'notes.md', { status: 'conflict', code: 'name-exists', args: { path: 'm/sub/notes.md' } }),
      })
      listAnswer = async ({ query }) => answer(query ? [row(hit, 'Instruction')] : [row('m/b.md', 'Instruction')])
      const { actions } = renderPane()
      await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
      newFrom(body(), 'markdown')
      await waitFor(() => expect(calls('library.newFile')).toHaveLength(1))
      fireEvent.change(screen.getByRole('searchbox', { name: 'Search' }), { target: { value: 'New' } })
      await waitFor(() => expect(rowPaths()).toEqual([hit]))
      await act(async () => made.settle.ok({ path: hit }))
      const field = screen.getByRole('textbox', { name: 'Name' })
      fireEvent.change(field, { target: { value: 'notes.md' } })
      const selects = actions.select.mock.calls.length
      await act(async () => {
        fireEvent.keyDown(field, { key: 'Enter' })
      })
      expect(calls('library.rename')).toHaveLength(1)
      const again = (await screen.findByRole('textbox', { name: 'Name' })) as HTMLInputElement
      expect(again).not.toBe(field)
      expect(rowOf(hit).contains(again)).toBe(true)
      expect(again.value).toBe('notes.md')
      expect(screen.getByRole('alert').textContent).toBe('Could not rename New markdown.md: the name notes.md is already used')
      expect(actions.select).toHaveBeenCalledTimes(selects)
    })

    it('after Enter, a search meanwhile that does not hold the new item: the reason is in the notice line — its field would not be drawn', async () => {
      const renamed = gate<unknown>()
      daemonHolding({ 'library.rename': () => renamed.promise })
      listAnswer = async ({ query }) => answer(query ? [] : [row('m/b.md', 'Instruction')])
      renderPane()
      await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
      newFrom(body(), 'folder')
      const field = await screen.findByRole('textbox', { name: 'Name' })
      fireEvent.change(field, { target: { value: 'notes' } })
      fireEvent.keyDown(field, { key: 'Enter' })
      await waitFor(() => expect(calls('library.rename')).toHaveLength(1))
      fireEvent.change(screen.getByRole('searchbox', { name: 'Search' }), { target: { value: 'zzz' } })
      await waitFor(() => expect(rowPaths()).toEqual([]))
      await act(async () => renamed.settle.ok(renameAnswer('m/New folder', 'notes', taken)))
      expect(screen.getByRole('alert').textContent).toBe('Could not rename New folder: the name notes is already used')
      expect(screen.getByRole('alert').hasAttribute('data-library-list-notice')).toBe(true)
    })

    it('a done row: the new path is selected and the drafts follow it', async () => {
      const { actions, field, renamed } = await typedNotes()
      fireEvent.keyDown(field, { key: 'Enter' })
      await waitFor(() => expect(calls('library.rename')).toHaveLength(1))
      await act(async () => renamed.settle.ok(renameAnswer('m/New folder', 'notes')))
      await waitFor(() => expect(actions.select).toHaveBeenLastCalledWith(['m/notes'], ['folder']))
      expect(drafts.callsOf('draft_apply_map')).toHaveLength(1)
      expect(screen.queryByRole('alert')).toBeNull()
      expect(screen.queryByRole('textbox', { name: 'Name' })).toBeNull()
    })
  })

  it("a mode key (HangulMode) or a held Enter's repeat on the list while Enter's rename is answered is no action — it opens nothing, and a refusal reopens the field", async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    const renamed = gate<unknown>()
    let made = false
    listAnswer = async () => answer([row('m/b.md', 'Instruction')], made ? [{ path: 'm/New folder', name: 'New folder' }] : [])
    daemonHolding({
      'library.rename': () => renamed.promise,
      'library.newFolder': async () => {
        made = true
        return { path: 'm/New folder' }
      },
    })
    const { actions } = renderPane()
    await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
    newFrom(body(), 'folder')
    const field = await screen.findByRole('textbox', { name: 'Name' })
    fireEvent.change(field, { target: { value: 'bad:name' } })
    fireEvent.keyDown(field, { key: 'Enter' })
    await waitFor(() => expect(calls('library.rename')).toHaveLength(1))
    // Enter handed the focus to the list, whose focused row is the new folder: the repeat lands on the list's own key handler.
    expect(document.activeElement).toBe(body())
    await waitFor(() => expect(rowOf('m/New folder')).toBeTruthy())
    fireEvent.keyDown(body(), { key: 'HangulMode' })
    fireEvent.keyDown(body(), { key: 'Enter', repeat: true })
    expect(actions.navigate).not.toHaveBeenCalled()
    await act(async () => renamed.settle.no(refused()))
    const again = (await screen.findByRole('textbox', { name: 'Name' })) as HTMLInputElement
    expect(again.value).toBe('bad:name')
  })

  it.each([
    ['Enter', 'notes'],
    ['Escape', null],
  ] as const)('%s in the name field hands the focus to the list, not <body>', async (key, typed) => {
    daemonHolding({})
    renderPane()
    await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
    newFrom(body(), 'folder')
    const field = await screen.findByRole('textbox', { name: 'Name' })
    field.focus()
    if (typed !== null) fireEvent.change(field, { target: { value: typed } })
    fireEvent.keyDown(field, { key })
    expect(document.activeElement).toBe(body())
  })

  describe('a name field scrolled out of the virtual window', () => {
    const scrollBody = (top: number) =>
      act(() => {
        Object.defineProperty(body(), 'scrollTop', { configurable: true, value: top })
        body().dispatchEvent(new Event('scroll'))
      })
    async function typedThenScrolledOut() {
      daemonHolding({})
      listAnswer = async () => answer(Array.from({ length: 80 }, (_, i) => row(`m/a${String(i).padStart(2, '0')}.md`, 'Instruction')))
      renderPane()
      await waitFor(() => expect(rowOf('m/a00.md')).toBeTruthy())
      newFrom(body(), 'folder')
      const field = await screen.findByRole('textbox', { name: 'Name' })
      field.focus()
      fireEvent.change(field, { target: { value: 'typed' } })
      scrollBody(36 * 60)
      await waitFor(() => expect(screen.queryByRole('textbox', { name: 'Name' })).toBeNull())
    }

    it('comes back with what was typed and the focus', async () => {
      await typedThenScrolledOut()
      scrollBody(0)
      const field = (await screen.findByRole('textbox', { name: 'Name' })) as HTMLInputElement
      expect(field.value).toBe('typed')
      expect(document.activeElement).toBe(field)
    })

    it('comes back with what was typed but leaves the focus where it moved meanwhile', async () => {
      await typedThenScrolledOut()
      const box = screen.getByRole('searchbox', { name: 'Search' })
      box.focus()
      scrollBody(0)
      const field = (await screen.findByRole('textbox', { name: 'Name' })) as HTMLInputElement
      expect(field.value).toBe('typed')
      expect(document.activeElement).toBe(box)
    })

    it('a press elsewhere meanwhile leaves it as a blur would: what was typed is sent and no field comes back', async () => {
      await typedThenScrolledOut()
      fireEvent.pointerDown(screen.getByRole('searchbox', { name: 'Search' }))
      await waitFor(() => expect(calls('library.rename')).toEqual([{ path: 'm/New folder', name: 'typed', root_generation: 1n }]))
      scrollBody(0)
      await waitFor(() => expect(rowOf('m/a00.md')).toBeTruthy())
      expect(screen.queryByRole('textbox', { name: 'Name' })).toBeNull()
    })
  })
})

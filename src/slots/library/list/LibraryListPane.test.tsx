import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'

import type {
  LibraryDeleteArgs,
  LibraryDeleteOk,
  LibraryDeletePlanArgs,
  LibraryDeletePlanOk,
  LibraryListOk,
  LibraryRenameOk,
  LibraryStatusOk,
} from '../../../api/busTypes'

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
import { __resetRegistryForTest, CommandFailure, getCommand, run as runCommand } from '../../../commands/registry'
import type { LibraryActions } from '../libraryActions'
import { clearLibraryQueriesForTest, invalidateLibrary, LibraryQueryProvider } from '../libraryQueries'
import type { LibraryViewState } from '../libraryViewStore'
import type { LibraryPaneProps } from '../paneProps'
import { resetModalCloseForTest } from '../../../components/ui/modalStack'
import { pressButton } from '../../../components/ui/testing/pressButton'
import { TabShownContext } from '../../../components/ui/tabShown'
import { registerOpenPopup } from '../../../keymap/openPopups'
import { useBackLayer } from '../../../device/backLayers'
import { __resetKeyFailuresForTest, keyFailures } from '../../../keymap/keyFailures'
import { Modal } from '../../../components/ui/Modal'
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
  let tabShown = true
  const props = (v: Partial<LibraryViewState>): LibraryPaneProps => ({
    number: 2,
    view: viewState(v),
    status: shownStatus,
    actions,
  })
  // Inside a library slot's root, which (like `LayoutLeaf`) has its own context menu.
  const ui = (v: Partial<LibraryViewState>) => (
    <TabShownContext value={tabShown}>
      <LibraryQueryProvider>
        <div data-library-slot="2" onContextMenu={slotMenu}>
          <LibraryListPane {...props(v)} />
        </div>
      </LibraryQueryProvider>
    </TabShownContext>
  )
  const result = render(ui(over))
  return {
    actions,
    unmount: result.unmount,
    /** The tab around the pane is shown or not. */
    showTab: (shown: boolean) => {
      tabShown = shown
      result.rerender(ui(over))
    },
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
  const none = { detached: [], detached_exact: [], written: [], skipped: [], trees: [], agents: [], stopped: null, new_agent_preset: null }
  return refusal === undefined
    ? { ...none, items: [{ path, status: 'done', to, trashed: [], original: null, left: [], code: null, args: null }], mapping: [{ from: path, to, exact: false }] }
    : { ...none, items: [{ path, to: null, trashed: [], original: null, left: [], ...refusal }], mapping: [] }
}
/** A refusal of `library.rename` as the daemon sends it. */
const renameRefusal = (code: 'CONFLICT' | 'INVALID_ARGUMENT', word: string, args: unknown) =>
  new BusCommandError({ code, message: `library.rename: ${word}`, args: { code: word, args } })
const invalidName = (name: string) => renameRefusal('INVALID_ARGUMENT', 'item-path-invalid', { path: name, why: "':' is not allowed" })
/** `library.rename` done as asked; with `detach_refs` the item is a lone SKILL.md or hooks.json that m/p.yaml refers to. */
function renamedAs(args: unknown): LibraryRenameOk {
  const { path, name, detach_refs } = args as { path: string; name: string; detach_refs?: boolean }
  const done = renameAnswer(path, name)
  return detach_refs ? { ...done, detached: [path], detached_exact: [path.slice(0, path.lastIndexOf('/'))], written: ['m/p.yaml'] } : done
}
/** The lines of a preset with a skill or hook and other files of its folder, and those left once the lone marker file at `marker` went with its references. */
function linesAround(marker: string) {
  const folder = marker.slice(0, marker.lastIndexOf('/'))
  return { whole: [folder, marker, `${folder}/ref.md`, 'm/x.md'], left: [`${folder}/ref.md`, 'm/x.md'] }
}
const instructionsOf = (lists: unknown) => (lists as { instructions: { path: string }[] }).instructions.map(entry => entry.path)
const instructionList = (...paths: string[]) => ({ instructions: paths.map(path => ({ path, backend: null })) })
/** The plain folders of the fake library; the ones a test makes or renames join it. */
let plain: Set<string>
/** What `library.read` answers: only an item is known — no plain folder, and no file of a name that makes none. */
function readAnswer(args: unknown): unknown {
  const { path } = args as { path: string }
  const name = path.slice(path.lastIndexOf('/') + 1)
  if (!plain.has(path) && (!name.includes('.') || /\.(md|ya?ml)$/i.test(name) || name === 'hooks.json')) return {}
  throw new BusCommandError({ code: 'NOT_FOUND', message: 'library.read: not-found', args: { code: 'not-found', args: { path } } })
}
const listCalls = () => daemon.busCommand.mock.calls.filter(([n]) => n === 'library.list').map(([, a]) => a)
const menuItem = (id: string) => document.querySelector(`[data-library-list-menu-item="${id}"]`) as HTMLElement
const body = () => document.querySelector('[data-library-list-body]') as HTMLElement
/** The mouse button goes down on `el`, as a browser sends it: the focus then goes to what is focusable around it, else to nothing. */
const holdOn = (el: HTMLElement, init: MouseEventInit = {}) => {
  fireEvent.pointerDown(el, { pointerType: 'mouse', buttons: 1, ...init })
  if (!fireEvent.mouseDown(el, { buttons: 1, ...init })) return
  const takes = el.closest<HTMLElement>('[tabindex], button, input')
  act(() => (takes === null ? (document.activeElement as HTMLElement).blur() : takes.focus()))
}
/** The button held on `el` goes up there; its click. */
const letGo = (el: HTMLElement) => {
  fireEvent.pointerUp(el, { pointerType: 'mouse' })
  fireEvent.mouseUp(el)
  fireEvent.click(el, { detail: 1 })
}
/** The person presses `el`; what waits for the end of a press runs later (`settled`). */
const pressOn = (el: HTMLElement) => {
  holdOn(el)
  letGo(el)
}
/** The tasks an event left behind have run. */
const settled = () => act(async () => void (await new Promise(resolve => setTimeout(resolve, 0))))
/** What a field says is wrong with it. */
const refusalOf = (field: HTMLElement) => document.getElementById(field.getAttribute('aria-describedby') ?? '')?.textContent ?? null

beforeEach(() => {
  __resetRegistryForTest()
  slotMenu.mockClear()
  shell.invoke.mockClear()
  daemon.busCommand.mockReset()
  daemon.busCommand.mockImplementation(async (name, args) => {
    if (name === 'library.list') return listAnswer(args as Parameters<typeof listAnswer>[0])
    if (name === 'library.refresh') return { changed: 0, problems: [], no_kind: [], skipped_links: [], errors: [] }
    if (name === 'library.read') return readAnswer(args)
    return {}
  })
  plain = new Set(['m/sub'])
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

  it('the box of the table says that its bars hide (ADR-0602)', async () => {
    renderPane()
    await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
    expect(body().classList.contains('engram-scrollbar-hides')).toBe(true)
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
          return renameAnswer('m/New markdown (2).md', 'notes.md')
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
    // The shell has taken the first selection by the time it tells the next.
    await settled()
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
        throw invalidName('team.yaml')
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
    expect(screen.getByRole('alert').textContent).toBe('Could not rename New preset.yaml: the name team.yaml is not valid as a file or folder name')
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

  it('an item row has it in its own group before Rename; a folder row has none', async () => {
    renderPane()
    await waitFor(() => expect(rowOf('m/sub')).toBeTruthy())
    fireEvent.contextMenu(rowOf('m/b.md'))
    expect(menuShape()).toEqual(['open', 'new', '|', 'show-in-graph', '|', 'rename', 'delete', '|', 'refresh'])
    expect(menuItem('show-in-graph').textContent).toBe('Show in reference graph')
    fireEvent.mouseDown(document.body)
    fireEvent.contextMenu(rowOf('m/skill'))
    expect(menuShape()).toEqual(['open', 'new', '|', 'show-in-graph', '|', 'rename', 'delete', '|', 'refresh'])
    fireEvent.mouseDown(document.body)
    fireEvent.contextMenu(rowOf('m/a.yaml'))
    expect(menuShape()).toEqual(['new', '|', 'show-in-graph', '|', 'rename', 'delete', '|', 'refresh'])
    fireEvent.mouseDown(document.body)
    fireEvent.contextMenu(rowOf('m/sub'))
    expect(menuShape()).toEqual(['open', 'new', '|', 'rename', 'delete', '|', 'refresh'])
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
    expect(menuShape()).toEqual(['open', '|', 'show-in-graph', '|', 'rename', 'delete', '|', 'refresh'])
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
  const refused = () => invalidName('bad:name')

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
      expect(screen.getByRole('alert').textContent).toContain('Could not rename New folder: the name bad:name is not valid as a file or folder name')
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
      pressOn(rowOf('m/b.md'))
      await settled()
      await act(async () => renamed.settle.no(refused()))
      expect(screen.getByRole('alert').textContent).toContain('Could not rename New folder: the name bad:name is not valid as a file or folder name')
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
    pressOn(body())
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
      expect(refusalOf(again)).toBe(text)
      expect(document.activeElement).toBe(again)
      expect(screen.getAllByRole('alert').map(a => a.textContent)).toEqual([text])
      expect(actions.select).toHaveBeenCalledTimes(selects)
      expect(drafts.callsOf('draft_apply_map')).toEqual([])
    })

    it.each(cases)('%s after a click elsewhere: the reason is in the notice line, no field opens, nothing is selected, the drafts are left alone', async (_status, refusal, text) => {
      const { actions, renamed } = await typedNotes()
      pressOn(body())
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

  describe('a name field scrolled out of the drawn window', () => {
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
      const field = (await screen.findByRole('textbox', { name: 'Name' })) as HTMLInputElement
      fireEvent.change(field, { target: { value: 'typed' } })
      scrollBody(36 * 60)
      await waitFor(() => expect(rowOf('m/a00.md')).toBeUndefined())
      return field
    }

    it('stays mounted with what was typed and the focus, so a key typed then still goes into it and sends nothing', async () => {
      const field = await typedThenScrolledOut()
      expect(field.isConnected).toBe(true)
      expect(field.value).toBe('typed')
      expect(document.activeElement).toBe(field)
      fireEvent.keyDown(field, { key: 'a' })
      expect(calls('library.rename')).toEqual([])
      expect(field.isConnected).toBe(true)
    })

    it('a press elsewhere leaves it: what was typed is sent and no field comes back', async () => {
      await typedThenScrolledOut()
      pressOn(screen.getByRole('searchbox', { name: 'Search' }))
      await waitFor(() => expect(calls('library.rename')).toEqual([{ path: 'm/New folder', name: 'typed', root_generation: 1n }]))
      scrollBody(0)
      await waitFor(() => expect(rowOf('m/a00.md')).toBeTruthy())
      expect(screen.queryByRole('textbox', { name: 'Name' })).toBeNull()
    })
  })
})

describe('LibraryListPane — rename (S90, ADR-0581)', () => {
  const ROWS = [
    row('m/b.md', 'Instruction'),
    row('m/a.yaml', 'Preset'),
    row('m/skill', 'Skill'),
    row('m/hook', 'Hook'),
    row('m/hooks.json', 'HookFile'),
    row('m/link', null, { state: { code: 'path-through-link', args: {} } }),
  ]
  let dispose: (() => void) | null = null
  let rename: (args: Record<string, unknown>) => Promise<unknown>
  let drafts: ReturnType<typeof installFakeDraftShell>
  let errors: ReturnType<typeof vi.spyOn>
  beforeEach(() => {
    errors = vi.spyOn(console, 'error').mockImplementation(() => {})
    drafts = installFakeDraftShell()
    dispose = installKeybindings()
    rename = async args => renamedAs(args)
    listAnswer = async () => answer(ROWS, [{ path: 'm/v1.2', name: 'v1.2' }])
    daemon.busCommand.mockImplementation(async (name, args) => {
      if (name === 'library.list') return listAnswer(args as Parameters<typeof listAnswer>[0])
      if (name === 'library.status') return STATUS
      if (name === 'library.newFile') return { path: 'm/New markdown.md' }
      if (name === 'library.rename') {
        const { path, name: to } = args as { path: string; name: string }
        if (plain.has(path)) plain.add(path.slice(0, path.lastIndexOf('/') + 1) + to)
        return rename(args as Record<string, unknown>)
      }
      if (name === 'library.read') return readAnswer(args)
      return {}
    })
    plain = new Set(['m/v1.2'])
  })
  afterEach(() => {
    dispose?.()
    dispose = null
    removeFakeDraftShell()
    errors.mockRestore()
  })

  const sent = () => daemon.busCommand.mock.calls.filter(([n]) => n === 'library.rename').map(([, a]) => a)
  const reads = () => daemon.busCommand.mock.calls.filter(([n]) => n === 'library.read').map(([, a]) => a)
  const field = () => screen.queryByRole('textbox', { name: 'Name' }) as HTMLInputElement | null
  const notice = () => document.querySelector('[data-library-list-notice]')?.textContent ?? null
  const dialog = (id: string) => screen.queryByTestId(`library-rename-${id}-overlay`)
  const press = (id: string) => act(async () => pressButton(screen.getByTestId(`library-rename-${id}`)))
  async function shown(over: Partial<LibraryViewState> = {}, status?: LibraryPaneProps['status']) {
    const pane = renderPane(over, status)
    await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
    return pane
  }
  /** Clicks the row, then F2 with the focus on the list. */
  function f2(path: string, click: MouseEventInit = {}) {
    fireEvent.click(rowOf(path), click)
    body().focus()
    return fireEvent.keyDown(body(), { key: 'F2' })
  }
  async function type(name: string) {
    const input = field()!
    fireEvent.change(input, { target: { value: name } })
    await act(async () => void fireEvent.keyDown(input, { key: 'Enter' }))
  }

  describe('F2', () => {
    it.each([
      ['m/b.md', 'b'],
      ['m/a.yaml', 'a'],
      ['m/hooks.json', 'hooks'],
      ['m/skill', 'skill'],
      ['m/hook', 'hook'],
      ['m/v1.2', 'v1.2'],
    ])('on %s opens its name field with "%s" selected and the focus in it; the key goes no further', async (path, stem) => {
      await shown()
      expect(f2(path)).toBe(false)
      const input = field()!
      expect(rowOf(path).contains(input)).toBe(true)
      expect(document.activeElement).toBe(input)
      expect(input.value.slice(input.selectionStart!, input.selectionEnd!)).toBe(stem)
      expect(input.value).toBe(path.slice(2))
    })

    it('with several selected renames the focused one alone; then the new path is the selection', async () => {
      const { actions } = await shown()
      fireEvent.click(rowOf('m/a.yaml'))
      f2('m/b.md', { ctrlKey: true })
      expect(actions.select).toHaveBeenLastCalledWith(['m/a.yaml', 'm/b.md'], ['preset', 'instruction'])
      expect(rowOf('m/b.md').contains(field())).toBe(true)
      await type('c.md')
      expect(sent()).toEqual([{ path: 'm/b.md', name: 'c.md', root_generation: 1n }])
      expect(actions.select).toHaveBeenLastCalledWith(['m/c.md'], ['instruction'])
      expect(document.activeElement).toBe(body())
    })

    it.each([
      ['a plain folder', 'm/v1.2', 'v2', 'folder'],
      ['a plain folder with a dot in its new name', 'm/v1.2', 'v1.3', 'folder'],
      ['a skill', 'm/skill', 'review', 'skill'],
      ['a hook', 'm/hook', 'stop', 'hook'],
    ])('%s keeps the selection and the focus under its new name, and no read asks whether the library has it', async (_what, path, name, kind) => {
      const { actions } = await shown({ selection: [path] })
      f2(path)
      const [to, rows] = [`m/${name}`, ROWS.filter(r => r.path !== path)]
      listAnswer = async () => (kind === 'folder' ? answer(rows, [{ path: to, name }]) : answer([...rows, row(to, kind === 'skill' ? 'Skill' : 'Hook')]))
      await type(name)
      await waitFor(() => expect(rowOf(to)).toBeTruthy())
      expect(actions.select).toHaveBeenLastCalledWith([to], [kind])
      expect(rowOf(to).hasAttribute('data-focused')).toBe(true)
      expect(reads()).toEqual([])
    })

    it('Enter on the unchanged name and Esc send nothing and give the focus to the list', async () => {
      listAnswer = async () => answer([row('m/b.md', 'Instruction'), row('m/ spaced.md', 'Instruction')])
      await shown()
      f2('m/ spaced.md')
      await type(' spaced.md')
      expect(field()).toBeNull()
      f2('m/b.md')
      fireEvent.change(field()!, { target: { value: 'c.md' } })
      fireEvent.keyDown(field()!, { key: 'Escape' })
      expect(field()).toBeNull()
      expect(document.activeElement).toBe(body())
      expect(sent()).toEqual([])
    })

    it('does nothing on a focused row the list no longer shows, nor with no focused row', async () => {
      await shown()
      body().focus()
      fireEvent.keyDown(body(), { key: 'F2' })
      expect(field()).toBeNull()
      fireEvent.click(rowOf('m/b.md'))
      listAnswer = async () => answer([row('m/a.yaml', 'Preset')])
      await act(async () => invalidateLibrary())
      await waitFor(() => expect(rowOf('m/b.md')).toBeUndefined())
      body().focus()
      fireEvent.keyDown(body(), { key: 'F2' })
      expect(field()).toBeNull()
    })

    it('is left alone in the search box and in the name field', async () => {
      await shown()
      fireEvent.click(rowOf('m/b.md'))
      const box = screen.getByRole('searchbox', { name: 'Search' })
      box.focus()
      expect(fireEvent.keyDown(box, { key: 'F2' })).toBe(true)
      expect(field()).toBeNull()
      f2('m/b.md')
      expect(fireEvent.keyDown(field()!, { key: 'F2' })).toBe(true)
      expect(field()).not.toBeNull()
    })

    it('scrolls to the focused row first when it is out of the drawn window', async () => {
      const scrollTo = vi.fn()
      const before = Object.getOwnPropertyDescriptor(Element.prototype, 'scrollTo')
      Object.defineProperty(Element.prototype, 'scrollTo', { configurable: true, value: scrollTo })
      try {
        listAnswer = async () => answer(Array.from({ length: 80 }, (_, i) => row(`m/b${i === 0 ? '' : String(i).padStart(2, '0')}.md`, 'Instruction')))
        await shown()
        fireEvent.click(rowOf('m/b.md'))
        act(() => {
          Object.defineProperty(body(), 'scrollTop', { configurable: true, value: 36 * 60 })
          body().dispatchEvent(new Event('scroll'))
        })
        await waitFor(() => expect(rowOf('m/b.md')).toBeUndefined())
        scrollTo.mockClear()
        body().focus()
        fireEvent.keyDown(body(), { key: 'F2' })
        await waitFor(() => expect(scrollTo).toHaveBeenCalled())
        expect(scrollTo.mock.calls[0][0]).toMatchObject({ top: 0 })
      } finally {
        if (before) Object.defineProperty(Element.prototype, 'scrollTo', before)
        else delete (Element.prototype as { scrollTo?: unknown }).scrollTo
      }
    })

    it('before the library status is read the rename is refused with that reason, and nothing opens', async () => {
      await shown({}, { data: undefined, error: null, isPending: true, isFetching: true })
      f2('m/b.md')
      expect(field()).toBeNull()
      expect(notice()).toContain('Could not rename b.md: The library is not ready yet — try again.')
    })

    it('the rename goes under the generation read as the field opened', async () => {
      const { rerender } = await shown()
      f2('m/b.md')
      rerender({}, { ...STATUS_READ, data: { ...STATUS, root_generation: 2n } })
      await type('c.md')
      expect(sent()).toEqual([{ path: 'm/b.md', name: 'c.md', root_generation: 1n }])
    })

    it('a row that leaves the list while its field is open is not drawn on', async () => {
      await shown()
      f2('m/b.md')
      listAnswer = async () => answer([row('m/a.yaml', 'Preset')])
      await act(async () => invalidateLibrary())
      await waitFor(() => expect(rowOf('m/b.md')).toBeUndefined())
      expect(field()).toBeNull()
    })
  })

  describe('the menu', () => {
    it("has Rename with its key after what modifies the item; it renames the menu's own row and takes the focus into the field", async () => {
      await shown()
      fireEvent.click(rowOf('m/a.yaml'))
      screen.getByRole('searchbox', { name: 'Search' }).focus()
      fireEvent.contextMenu(rowOf('m/b.md'))
      expect(menuItem('rename').textContent).toBe('RenameF2')
      await act(async () => void fireEvent.click(menuItem('rename')))
      expect(rowOf('m/b.md').contains(field())).toBe(true)
      expect(document.activeElement).toBe(field())
    })

    it('a finger gets there by a long press, and the field takes the focus', async () => {
      await shown()
      try {
        mainPointer('finger')
        longPress(rowOf('m/b.md'))
        await act(async () => void tap(menuItem('rename'), 1000))
        expect(rowOf('m/b.md').contains(field())).toBe(true)
        expect(document.activeElement).toBe(field())
      } finally {
        mainPointer('mouse')
      }
    })

    it('on a row inside a selection of several, the row it opened on', async () => {
      const { actions } = await shown({ selection: ['m/a.yaml', 'm/b.md'] })
      fireEvent.contextMenu(rowOf('m/a.yaml'))
      await act(async () => void fireEvent.click(menuItem('rename')))
      expect(rowOf('m/a.yaml').contains(field())).toBe(true)
      expect(actions.select).not.toHaveBeenCalled()
    })

    it('the row of a folder behind a link has it dimmed with the reason, and F2 does nothing', async () => {
      await shown()
      fireEvent.contextMenu(rowOf('m/link'))
      expect(menuItem('rename').getAttribute('aria-disabled')).toBe('true')
      expect(menuItem('rename').title).toBe('the path goes through a link inside the library')
      fireEvent.keyDown(menuItem('rename'), { key: 'Escape' })
      f2('m/link')
      expect(field()).toBeNull()
    })

    it.each([
      ['m', 'Rename this folder in the folder tree'],
      ['built-in', 'The built-in folder cannot be renamed'],
    ])("at the library's top the row %s has it dimmed with the reason, and F2 does nothing", async (path, reason) => {
      listAnswer = async () => answer([], [{ path: 'm', name: 'm', state: 'ok' }, { path: 'built-in', name: 'built-in', state: 'ok' }])
      renderPane({ folder: null })
      await waitFor(() => expect(rowOf(path)).toBeTruthy())
      fireEvent.contextMenu(rowOf(path))
      expect(menuItem('rename').getAttribute('aria-disabled')).toBe('true')
      expect(menuItem('rename').title).toBe(reason)
      fireEvent.keyDown(menuItem('rename'), { key: 'Escape' })
      f2(path)
      expect(field()).toBeNull()
    })
  })

  describe('the command, as an agent runs it', () => {
    const run = (args?: Record<string, unknown>) => {
      let answered: unknown
      act(() => {
        answered = runCommand(LIBRARY_COMMANDS.rename, args)
      })
      return answered
    }
    it('takes a library number and a path, and leaves the focus where the person has it', async () => {
      await shown()
      const box = screen.getByRole('searchbox', { name: 'Search' })
      box.focus()
      expect(run({ number: 2, path: 'm/b.md' })).toBe(true)
      expect(rowOf('m/b.md').contains(field())).toBe(true)
      expect(document.activeElement).toBe(box)
      expect(run({ number: 2, path: 'm/none.md' })).toBe(false)
      expect(run({ number: 3, path: 'm/b.md' })).toBe(false)
      expect(run({ number: 2, path: 'm/link' })).toBe(false)
      expect(() => run({ number: '2' })).toThrow('number')
      expect(() => run({ path: 2 })).toThrow('path')
    })
  })

  describe('a changed extension', () => {
    it.each([
      ['changed', 'm/b.md', 'b.txt'],
      ['dropped', 'm/b.md', 'b'],
      ['of a preset', 'm/a.yaml', 'a.md'],
      ['of hooks.json', 'm/hooks.json', 'hooks.txt'],
    ])('%s asks first, Cancel the default: a no sends nothing and gives the focus back to the list', async (_what, path, name) => {
      await shown()
      f2(path)
      await type(name)
      const box = await screen.findByTestId('library-rename-extension-overlay')
      expect(box.textContent).toContain(`Rename '${path.slice(2)}' to '${name}'?`)
      expect(box.textContent).toContain('If you change a file name extension, the file might become unusable.')
      expect(document.activeElement).toBe(screen.getByTestId('library-rename-extension-cancel'))
      await press('extension-cancel')
      expect(dialog('extension')).toBeNull()
      expect(sent()).toEqual([])
      expect(field()).toBeNull()
      expect(notice()).toBeNull()
      expect(document.activeElement).toBe(body())
    })

    it('a yes renames, and the drafts of the preset follow', async () => {
      const { actions } = await shown()
      f2('m/a.yaml')
      await type('a.yml')
      await press('extension-confirm')
      expect(sent()).toEqual([{ path: 'm/a.yaml', name: 'a.yml', root_generation: 1n }])
      expect(drafts.callsOf('draft_apply_map')).toHaveLength(1)
      expect(actions.select).toHaveBeenLastCalledWith(['m/a.yml'], ['preset'])
      expect(document.activeElement).toBe(body())
    })

    it('a refusal after the yes opens the field again with what was typed', async () => {
      rename = async () => renameAnswer('m/b.md', 'b.txt', { status: 'conflict', code: 'name-exists', args: {} })
      await shown()
      f2('m/b.md')
      await type('b.txt')
      // The press of the answer is not one that leaves the rename — nor, by now, still the F2 that opened the field.
      await act(async () => void (await new Promise(resolve => setTimeout(resolve, 0))))
      fireEvent.pointerDown(screen.getByTestId('library-rename-extension-confirm'))
      await press('extension-confirm')
      expect(field()!.value).toBe('b.txt')
      expect(refusalOf(field()!)).toBe('Could not rename b.md: the name b.txt is already used')
      expect(document.activeElement).toBe(field())
    })

    it('it asks after a click elsewhere too, and the focus goes back to what was clicked', async () => {
      await shown()
      f2('m/b.md')
      const box = screen.getByRole('searchbox', { name: 'Search' })
      // The press is another event than the F2 that opened the field.
      await act(async () => void (await new Promise(resolve => setTimeout(resolve, 0))))
      fireEvent.change(field()!, { target: { value: 'b.txt' } })
      holdOn(box)
      await settled()
      expect(dialog('extension')).toBeNull()
      letGo(box)
      expect(dialog('extension')).toBeNull()
      await screen.findByTestId('library-rename-extension-overlay')
      await press('extension-cancel')
      expect(sent()).toEqual([])
      expect(document.activeElement).toBe(box)
    })

    it('it asks for the name field after New too', async () => {
      await shown()
      fireEvent.contextMenu(body())
      fireEvent.mouseEnter(document.querySelector('[data-library-list-menu-container="new"]')!)
      fireEvent.click(menuItem('markdown'))
      await screen.findByRole('textbox', { name: 'Name' })
      await type('notes.txt')
      await press('extension-confirm')
      expect(sent()).toEqual([{ path: 'm/New markdown.md', name: 'notes.txt', root_generation: 1n }])
    })

    it.each([
      ['its letter case', 'm/b.md', 'B.MD'],
      ['a folder with a dot', 'm/v1.2', 'v2'],
      ['a skill folder', 'm/skill', 'skill.old'],
    ])('no question for %s', async (_what, path, name) => {
      await shown()
      f2(path)
      await type(name)
      expect(dialog('extension')).toBeNull()
      expect(sent()).toEqual([{ path, name, root_generation: 1n }])
    })
  })

  describe('a question of the daemon', () => {
    const plan = { presets: ['m/p.yaml', 'm/q.yaml'], agents: [] }
    const marker = (word: string, digest = 'dg', over: object = plan) =>
      renameRefusal('CONFLICT', word, {
        plan: over,
        plan_digest: digest,
        forms: { keep: { yes: true }, detach: { yes: true, detach_refs: true, plan_digest: digest } },
      })
    /** Refuses as `asks` say, one per call, then renames. */
    const asking = (...asks: BusCommandError[]) => {
      rename = async args => {
        const next = asks.shift()
        if (next) throw next
        return renamedAs(args)
      }
    }
    const SKILL = 'm/review/SKILL.md'
    async function renameMarker(path = SKILL, name = 'old.md') {
      listAnswer = async () => answer([row('m/b.md', 'Instruction'), row(path, path.endsWith('SKILL.md') ? 'SkillFile' : 'HookFile')])
      const pane = await shown()
      f2(path)
      await type(name)
      return pane
    }

    it.each([
      ['skill-unconfirmed', SKILL, 'old.md', 'Without this file, the skill review disappears.'],
      ['hook-unconfirmed', 'm/stop/hooks.json', 'old.json', 'Without this file, the hook stop disappears.'],
    ])('%s: every referrer in a row, three buttons, Cancel the default; Cancel sends nothing more', async (word, path, name, line) => {
      asking(marker(word))
      await renameMarker(path, name)
      const box = await screen.findByTestId('library-rename-references-overlay')
      expect(box.textContent).toContain(line)
      expect(box.textContent).toContain('2 items reference it.')
      expect([...screen.getByTestId('library-referrers').querySelectorAll('li')].map(li => li.textContent)).toEqual(['m/p.yaml', 'm/q.yaml'])
      expect([...box.querySelectorAll('button')].map(b => b.textContent)).toEqual(['Rename and remove references too', 'Cancel', 'Rename'])
      // Wide enough for the three in one row.
      expect(box.querySelector<HTMLElement>('[role="alertdialog"]')!.style.maxWidth).toBe('440px')
      expect(document.activeElement).toBe(screen.getByTestId('library-rename-references-cancel'))
      await press('references-cancel')
      expect(sent()).toHaveLength(1)
      expect(field()).toBeNull()
      expect(notice()).toBeNull()
      expect(document.activeElement).toBe(body())
    })

    it('Rename keeps the references: a plain yes', async () => {
      asking(marker('skill-unconfirmed'))
      const { actions } = await renameMarker()
      await press('references-confirm')
      expect(sent()[1]).toEqual({ path: SKILL, name: 'old.md', root_generation: 1n, yes: true })
      expect(actions.select).toHaveBeenLastCalledWith(['m/review/old.md'], ['skill'])
    })

    it('Rename and remove references too sends the digest; a plan that changed meanwhile asks again with the new one', async () => {
      asking(marker('skill-unconfirmed', 'one'), marker('skill-unconfirmed', 'two', { presets: ['m/p.yaml'], agents: [] }))
      await renameMarker()
      expect(screen.getByTestId('library-rename-references-overlay').textContent).not.toContain('The library changed in the meantime')
      await press('references-alternative')
      await waitFor(() => expect(screen.getByTestId('library-rename-references-overlay').textContent).toContain('The library changed in the meantime'))
      expect(screen.getByTestId('library-rename-references-overlay').textContent).toContain('1 item references it.')
      // The shared dialog holds one that follows another for its first second.
      await waitFor(
        async () => {
          await press('references-alternative')
          expect(sent()).toHaveLength(3)
        },
        { timeout: 3000 },
      )
      const digests = sent().map(args => (args as { plan_digest?: string }).plan_digest)
      expect(digests).toEqual([undefined, 'one', 'two'])
      expect(sent()[2]).toEqual({ path: SKILL, name: 'old.md', root_generation: 1n, yes: true, detach_refs: true, plan_digest: 'two' })
    })

    it.each([
      ['skill-unconfirmed', SKILL, 'old.md'],
      ['hook-unconfirmed', 'm/stop/hooks.json', 'old.json'],
    ])('%s: with the references the drafts lose the lines the file lost, and keep the other files of that folder', async (word, path, name) => {
      const { whole, left } = linesAround(path)
      drafts.put('d', 'm/p.yaml', instructionList(...whole, 'm/new.md'), { baseline: instructionList(...whole) })
      asking(marker(word))
      await renameMarker(path, name)
      await press('references-alternative')
      await waitFor(() => expect(drafts.callsOf('draft_apply_map')).toHaveLength(1))
      const { current, baseline } = drafts.entry('d', 'm/p.yaml')!
      expect(instructionsOf(baseline)).toEqual(left)
      expect(instructionsOf(current)).toEqual([...left, 'm/new.md'])
    })

    it('a well-known built-in path: Cancel and Rename alone, with its lines', async () => {
      asking(
        renameRefusal('CONFLICT', 'well-known-unconfirmed', {
          plan: {
            presets: [],
            agents: [],
            default_slot: [{ id: '1', name: 'builder' }, { id: '2', name: 'builder' }],
            new_agent_preset_unset: true,
            roles: [{ role: 'priming', path: 'x' }, { role: 'default-settings', path: 'y' }],
          },
          plan_digest: 'dg',
          forms: { keep: { yes: true } },
        }),
      )
      await shown()
      f2('m/v1.2')
      await type('gone')
      const box = await screen.findByTestId('library-rename-references-overlay')
      expect([...box.querySelectorAll('button')].map(b => b.textContent)).toEqual(['Cancel', 'Rename'])
      for (const line of [
        '3 items reference it.',
        'Default slot of 2 agents',
        'Preset attached to new agents (not set)',
        'The priming will not load until restored.',
        'The default settings will not apply until restored.',
      ])
        expect(box.textContent).toContain(line)
      expect(box.textContent).not.toContain('disappears')
      expect([...box.querySelectorAll('li')].map(li => li.textContent)).toEqual(['builder', 'builder'])
      expect(document.activeElement).toBe(screen.getByTestId('library-rename-references-cancel'))
      await press('references-confirm')
      expect(sent()[1]).toEqual({ path: 'm/v1.2', name: 'gone', root_generation: 1n, yes: true })
    })
  })

  it('an invalid name opens the field again with the reason in words', async () => {
    rename = async () => {
      throw invalidName('a:b.md')
    }
    await shown()
    f2('m/b.md')
    await type('a:b.md')
    expect(field()!.value).toBe('a:b.md')
    expect(refusalOf(field()!)).toBe('Could not rename b.md: the name a:b.md is not valid as a file or folder name')
  })

  it('a stale generation ends the edit with a notice, is not sent again, and the status is read anew', async () => {
    rename = async () => {
      throw renameRefusal('CONFLICT', 'root-generation-stale', { given: 1, current: 2 })
    }
    const { actions } = await shown()
    f2('m/b.md')
    const reads = listCalls().length
    const selects = actions.select.mock.calls.length
    await type('c.md')
    expect(field()).toBeNull()
    expect(notice()).toBe('Could not rename b.md: the library folders changed since they were read — they are read again, try again')
    expect(sent()).toHaveLength(1)
    expect(actions.select).toHaveBeenCalledTimes(selects)
    await waitFor(() => expect(listCalls().length).toBeGreaterThan(reads))
  })

  it('references that did not follow are told in the notice line, a line for each with why; the rename stands', async () => {
    rename = async args => ({
      ...renamedAs(args),
      skipped: [
        { path: 'team', code: 'library-unavailable', args: { mount: 'team' } },
        { path: 'team/q.yaml', code: 'library-unavailable', args: { mount: 'team' } },
      ],
      stopped: { path: 'm/p.yaml', code: 'library-write-failed', args: { why: 'Access is denied.' }, message: 'library.rename: library-write-failed' },
    })
    const { actions } = await shown()
    f2('m/b.md')
    await type('c.md')
    expect(actions.select).toHaveBeenLastCalledWith(['m/c.md'], ['instruction'])
    expect(notice()).toBe('Some references still name the old path:\nteam/q.yaml: its library folder cannot be read\nm/p.yaml: Access is denied.')
  })

  it('a library folder that cannot be read says nothing about this item: a rename then ends without a notice', async () => {
    rename = async args => ({ ...renamedAs(args), skipped: [{ path: 'team', code: 'library-unavailable', args: { mount: 'team' } }] })
    const { actions } = await shown()
    f2('m/b.md')
    await type('c.md')
    expect(actions.select).toHaveBeenLastCalledWith(['m/c.md'], ['instruction'])
    expect(notice()).toBeNull()
  })

  describe('what is typed is sent only by the person’s own act', () => {
    const search = () => screen.getByRole('searchbox', { name: 'Search' })
    const half = (name = 'half') => fireEvent.change(field()!, { target: { value: name } })
    /** The renames wait for the test, in the order they were sent. */
    function holding() {
      const waiting: { ok: () => void; no: (e: unknown) => void }[] = []
      rename = args => new Promise((resolve, reject) => waiting.push({ ok: () => resolve(renamedAs(args)), no: reject }))
      return waiting
    }

    it('Tab sends it', async () => {
      await shown()
      f2('m/b.md')
      await settled()
      half('c.md')
      act(() => {
        fireEvent.keyDown(field()!, { key: 'Tab' })
        search().focus()
      })
      await settled()
      expect(sent()).toEqual([{ path: 'm/b.md', name: 'c.md', root_generation: 1n }])
      expect(field()).toBeNull()
    })

    it('a focus taken by a program sends nothing and leaves the field open with the text; a press elsewhere then sends it', async () => {
      await shown()
      f2('m/b.md')
      await settled()
      half('c.md')
      fireEvent.keyDown(field()!, { key: 'd' })
      await settled()
      act(() => search().focus())
      await settled()
      expect(sent()).toEqual([])
      expect(field()!.value).toBe('c.md')
      // Keys typed where the focus is now are not for the field.
      fireEvent.keyDown(search(), { key: 'x' })
      await settled()
      expect(sent()).toEqual([])
      expect(field()!.value).toBe('c.md')
      pressOn(search())
      await settled()
      expect(sent()).toEqual([{ path: 'm/b.md', name: 'c.md', root_generation: 1n }])
    })

    it('F2 with the focus back on the list goes to the field still open, whatever row is focused', async () => {
      await shown()
      f2('m/b.md')
      await settled()
      half('c.md')
      act(() => body().focus())
      fireEvent.keyDown(body(), { key: 'ArrowUp' })
      fireEvent.keyDown(body(), { key: 'F2' })
      expect(rowOf('m/b.md').contains(document.activeElement)).toBe(true)
      expect(field()!.value).toBe('c.md')
      expect(sent()).toEqual([])
    })

    it('a question for an earlier rename takes the focus and gives it back: the second row’s half-typed name stays, also while it is answered', async () => {
      const waiting = holding()
      await shown()
      f2('m/hooks.json')
      await type('stop.json')
      f2('m/b.md')
      await settled()
      half()
      await act(async () =>
        waiting[0].no(renameRefusal('CONFLICT', 'hook-unconfirmed', { plan: { presets: ['m/p.yaml'], agents: [] }, plan_digest: 'dg', forms: { keep: { yes: true } } })),
      )
      expect(dialog('references')).not.toBeNull()
      expect(document.activeElement).toBe(screen.getByTestId('library-rename-references-cancel'))
      await settled()
      fireEvent.pointerDown(screen.getByTestId('library-rename-references-cancel'))
      fireEvent.keyDown(screen.getByTestId('library-rename-references-cancel'), { key: 'Tab' })
      await settled()
      await press('references-cancel')
      expect(sent()).toEqual([{ path: 'm/hooks.json', name: 'stop.json', root_generation: 1n }])
      expect(field()!.value).toBe('half')
      expect(document.activeElement).toBe(field())
    })

    it.each([
      ['a key', () => fireEvent.keyDown(document.body, { key: 'x' })],
      ['a press', () => fireEvent.pointerDown(document.body)],
    ])('the row left the list: %s sends nothing, and the field does not come back with the row', async (_what, act2) => {
      await shown()
      f2('m/b.md')
      await settled()
      half()
      listAnswer = async () => answer([row('m/a.yaml', 'Preset')])
      await act(async () => invalidateLibrary())
      await waitFor(() => expect(field()).toBeNull())
      act2()
      listAnswer = async () => answer(ROWS)
      await act(async () => invalidateLibrary())
      await waitFor(() => expect(rowOf('m/b.md')).toBeTruthy())
      await settled()
      expect(sent()).toEqual([])
      expect(field()).toBeNull()
    })

    it("an agent's run while the person's field is open is refused with the reason, and touches neither the text nor the focus", async () => {
      await shown()
      f2('m/b.md')
      await settled()
      half()
      expect(() => runCommand(LIBRARY_COMMANDS.rename, { number: 2, path: 'm/a.yaml' })).toThrow(/a person is naming an item/)
      expect(() => runCommand(LIBRARY_COMMANDS.rename, { number: 2, path: 'm/b.md' })).toThrow(CommandFailure)
      await settled()
      expect(sent()).toEqual([])
      expect(field()!.value).toBe('half')
      expect(document.activeElement).toBe(field())
    })

    it("an agent's run is refused too while the person's Enter is answered; its own untouched field gives way", async () => {
      const waiting = holding()
      await shown()
      f2('m/b.md')
      await type('c.md')
      expect(() => runCommand(LIBRARY_COMMANDS.rename, { number: 2, path: 'm/a.yaml' })).toThrow(/a person is naming an item/)
      await act(async () => waiting[0].ok())
      const agent = (path: string) => act(() => void runCommand(LIBRARY_COMMANDS.rename, { number: 2, path }))
      agent('m/a.yaml')
      agent('m/skill')
      expect(rowOf('m/skill').contains(field())).toBe(true)
      // The person takes it over by going into it.
      act(() => field()!.focus())
      expect(() => runCommand(LIBRARY_COMMANDS.rename, { number: 2, path: 'm/a.yaml' })).toThrow(/a person is naming an item/)
      expect(sent()).toHaveLength(1)
    })

    it('Alt+Tab leaves the field open with the text and the focus; Enter sends it after', async () => {
      await shown()
      f2('m/b.md')
      await settled()
      half('c.md')
      // The window loses the focus: the field is told of a blur and stays the page's focused element.
      fireEvent.blur(field()!)
      await settled()
      expect(sent()).toEqual([])
      expect(document.activeElement).toBe(field())
      // Also after a press that moved no focus (the title row, which drags the window).
      fireEvent.pointerDown(document.body)
      fireEvent.blur(field()!)
      await settled()
      expect(sent()).toEqual([])
      expect(document.activeElement).toBe(field())
      await act(async () => void fireEvent.keyDown(field()!, { key: 'Enter' }))
      expect(sent()).toHaveLength(1)
    })

    it.each([
      ['isComposing', { isComposing: true }],
      ['keyCode 229', { keyCode: 229 }],
    ])('an Enter or Esc of the IME (%s) does not end the field', async (_what, init) => {
      await shown()
      f2('m/b.md')
      await settled()
      half()
      fireEvent.keyDown(field()!, { key: 'Enter', ...init })
      fireEvent.keyDown(field()!, { key: 'Escape', ...init })
      await settled()
      expect(sent()).toEqual([])
      expect(field()!.value).toBe('half')
      expect(document.activeElement).toBe(field())
    })

    describe('F2 again on the row before its rename is answered', () => {
      async function again(typed: string | null) {
        const waiting = holding()
        const pane = await shown()
        f2('m/b.md')
        await type('c.md')
        f2('m/b.md')
        await settled()
        if (typed !== null) half(typed)
        return { waiting, ...pane }
      }

      it.each([
        ['what is typed stays, with the caret at its end', 'dra', 'dra', [3, 3]],
        ['an untouched field takes the new name, selected', null, 'c.md', [0, 1]],
      ])('%s, on the row under its new path, with the focus', async (_what, typed, value, selection) => {
        const { waiting } = await again(typed)
        await act(async () => waiting[0].ok())
        // The list has not answered with the new path yet.
        expect(rowOf('m/b.md')).toBeUndefined()
        expect(rowOf('m/c.md').contains(field())).toBe(true)
        expect(field()!.value).toBe(value)
        await waitFor(() => expect(document.activeElement).toBe(field()))
        expect([field()!.selectionStart, field()!.selectionEnd]).toEqual(selection)
        listAnswer = async () => answer([row('m/c.md', 'Instruction'), row('m/a.yaml', 'Preset')])
        await act(async () => invalidateLibrary())
        await waitFor(() => expect(rowPaths()).toEqual(['m/a.yaml', 'm/c.md']))
        expect(field()!.value).toBe(value)
        expect(document.activeElement).toBe(field())
      })

      it('its own Enter before the answer goes to the new path, once the first is answered', async () => {
        const { waiting, actions } = await again('d.md')
        await act(async () => void fireEvent.keyDown(field()!, { key: 'Enter' }))
        expect(sent()).toHaveLength(1)
        await act(async () => waiting[0].ok())
        expect(sent()[1]).toEqual({ path: 'm/c.md', name: 'd.md', root_generation: 1n })
        await act(async () => waiting[1].ok())
        expect(actions.select).toHaveBeenLastCalledWith(['m/d.md'], ['instruction'])
        expect(document.activeElement).toBe(body())
      })

      it('a refusal of the first leaves the field alone and is told in the notice line', async () => {
        const { waiting } = await again('dra')
        await act(async () => waiting[0].no(invalidName('c.md')))
        expect(notice()).toContain('Could not rename b.md')
        expect(rowOf('m/b.md').contains(field())).toBe(true)
        expect(field()!.value).toBe('dra')
        expect(document.activeElement).toBe(field())
      })
    })

    describe('the field goes with its row', () => {
      const rowGone = async () => {
        listAnswer = async () => answer([row('m/a.yaml', 'Preset')])
        await act(async () => invalidateLibrary())
        await waitFor(() => expect(field()).toBeNull())
        await settled()
      }
      it('the list takes the focus it had', async () => {
        await shown()
        f2('m/b.md')
        await rowGone()
        expect(document.activeElement).toBe(body())
      })

      it('an agent’s move of the list to another folder too', async () => {
        const { rerender } = await shown()
        f2('m/b.md')
        await settled()
        half()
        rerender({ folder: 'elsewhere' })
        await settled()
        expect(field()).toBeNull()
        expect(document.activeElement).toBe(body())
        expect(sent()).toEqual([])
      })

      it('not where the person went elsewhere', async () => {
        await shown()
        f2('m/b.md')
        await settled()
        act(() => search().focus())
        await rowGone()
        expect(document.activeElement).toBe(search())
      })
    })

    it("an agent's run moves neither the focus nor the focused row, also with the focus on the list", async () => {
      const { actions } = await shown()
      fireEvent.click(rowOf('m/a.yaml'))
      act(() => body().focus())
      const selects = actions.select.mock.calls.length
      act(() => void runCommand(LIBRARY_COMMANDS.rename, { number: 2, path: 'm/b.md' }))
      await settled()
      expect(rowOf('m/b.md').contains(field())).toBe(true)
      expect(document.activeElement).toBe(body())
      expect(rowOf('m/a.yaml').hasAttribute('data-focused')).toBe(true)
      expect(actions.select).toHaveBeenCalledTimes(selects)
    })

    it("an agent's run before the library status is read is refused with that reason, not told to the person", async () => {
      await shown({}, { data: undefined, error: null, isPending: true, isFetching: true })
      expect(() => runCommand(LIBRARY_COMMANDS.rename, { number: 2, path: 'm/b.md' })).toThrow(/status is not read yet/)
      expect(notice()).toBeNull()
      expect(field()).toBeNull()
    })
  })

  describe('with the events of a browser, in their order', () => {
    const search = () => screen.getByRole('searchbox', { name: 'Search' })
    const half = (name: string) => fireEvent.change(field()!, { target: { value: name } })
    /** Enter as Chromium sends it: the keypress only after a keydown left alone, to what has the focus by then, and it clicks a button. */
    async function enter() {
      const goesOn = fireEvent.keyDown(document.activeElement!, { key: 'Enter' })
      await settled()
      const now = document.activeElement!
      if (goesOn && fireEvent.keyPress(now, { key: 'Enter', charCode: 13 }) && now instanceof HTMLButtonElement) fireEvent.click(now, { detail: 0 })
      fireEvent.keyUp(document.activeElement!, { key: 'Enter' })
      await settled()
    }
    /** The field open on `path` with `typed` in it. */
    async function naming(typed: string, path = 'm/b.md') {
      const pane = await shown()
      f2(path)
      await settled()
      half(typed)
      return pane
    }
    const refuse = () => {
      rename = async args => renameAnswer(args.path as string, args.name as string, { status: 'conflict', code: 'name-exists', args: {} })
    }

    describe('a key', () => {
      it('Enter with a changed extension: its keypress does not answer the question it opened', async () => {
        await naming('b.txt')
        await enter()
        expect(dialog('extension')).not.toBeNull()
        await press('extension-confirm')
        expect(sent()).toHaveLength(1)
      })

      it('the same after New', async () => {
        await shown()
        fireEvent.contextMenu(body())
        fireEvent.mouseEnter(document.querySelector('[data-library-list-menu-container="new"]')!)
        fireEvent.click(menuItem('markdown'))
        await screen.findByRole('textbox', { name: 'Name' })
        half('notes.txt')
        await enter()
        expect(dialog('extension')).not.toBeNull()
      })

      it('Esc ends in the field; the repeats of an Enter or Esc held since before do not end it', async () => {
        await naming('c.md')
        for (const key of ['Enter', 'Escape']) expect(fireEvent.keyDown(field()!, { key, repeat: true })).toBe(false)
        expect(field()!.value).toBe('c.md')
        expect(fireEvent.keyDown(field()!, { key: 'Escape' })).toBe(false)
        expect(field()).toBeNull()
        await settled()
        expect(sent()).toEqual([])
      })

      it.each([
        ['a new name', 'v2', 1],
        ['the name unchanged', 'v1.2', 0],
      ])('Tab with nothing to go to, %s: the list has the focus', async (_what, typed, renames) => {
        await naming(typed, 'm/v1.2')
        fireEvent.keyDown(field()!, { key: 'Tab' })
        act(() => field()!.blur())
        await settled()
        expect(field()).toBeNull()
        expect(document.activeElement).toBe(body())
        expect(sent()).toHaveLength(renames)
      })

      it('Tab to the location of a search hit: the list has the focus once the rename took that row away', async () => {
        let name = 'b.md'
        listAnswer = async () => answer([row(`m/sub/${name}`, 'Instruction')])
        renderPane()
        fireEvent.change(search(), { target: { value: 'm' } })
        await waitFor(() => expect(screen.getByRole('columnheader', { name: 'Location' })).toBeTruthy())
        f2('m/sub/b.md')
        await settled()
        half('c.md')
        rename = async args => {
          name = 'c.md'
          return renamedAs(args)
        }
        fireEvent.keyDown(field()!, { key: 'Tab' })
        act(() => screen.getByRole('button', { name: 'm/sub' }).focus())
        await waitFor(() => expect(rowPaths()).toEqual(['m/sub/c.md']))
        await settled()
        expect(document.activeElement).toBe(body())
      })
    })

    describe('a press elsewhere, held', () => {
      const more = (path: string) => rowOf(path).querySelector<HTMLElement>('[aria-haspopup="menu"]')!
      const filter = () => screen.getByRole('button', { name: 'Filter' })

      it.each([
        ['a row', () => rowOf('m/a.yaml'), (pane: Awaited<ReturnType<typeof shown>>) => expect(pane.actions.select).toHaveBeenLastCalledWith(['m/a.yaml'], ['preset'])],
        ['a column head', () => screen.getByRole('button', { name: /^Kind/ }), (pane: Awaited<ReturnType<typeof shown>>) => expect(pane.actions.setLayout).toHaveBeenCalled()],
      ])('on %s: the click does what it says, and only then the question comes', async (_what, el, did) => {
        const pane = await naming('b.txt')
        const target = el()
        holdOn(target)
        await settled()
        expect(dialog('extension')).toBeNull()
        expect(target.isConnected).toBe(true)
        letGo(target)
        did(pane)
        expect(dialog('extension')).toBeNull()
        await waitFor(() => expect(dialog('extension')).not.toBeNull())
        await press('extension-confirm')
        expect(sent()).toHaveLength(1)
      })

      it.each([
        ['the ⋮ of another row', () => more('m/a.yaml')],
        ['Filter', filter],
      ])('on %s: its menu stays until it is closed, then the question comes', async (_what, el) => {
        await naming('b.txt')
        holdOn(el())
        await settled()
        letGo(el())
        await settled()
        const menu = screen.getByRole('menu')
        expect(dialog('extension')).toBeNull()
        expect(sent()).toEqual([])
        // Tab closes a menu as Esc does, whose key is the keymap's.
        fireEvent.keyDown(menu, { key: 'Tab' })
        expect(screen.queryByRole('menu')).toBeNull()
        await waitFor(() => expect(dialog('extension')).not.toBeNull())
      })

      it('a menu closed by a press on a row: that press is over before the question comes', async () => {
        const { actions } = await naming('b.txt')
        pressOn(filter())
        await settled()
        const other = rowOf('m/a.yaml')
        holdOn(other)
        await settled()
        await settled()
        expect(screen.queryByRole('menu')).toBeNull()
        expect(dialog('extension')).toBeNull()
        letGo(other)
        expect(actions.select).toHaveBeenLastCalledWith(['m/a.yaml'], ['preset'])
        await waitFor(() => expect(dialog('extension')).not.toBeNull())
      })

      it("a right press: the row's menu comes, and the question once it is closed", async () => {
        await naming('b.txt')
        const target = rowOf('m/a.yaml')
        holdOn(target, { button: 2, buttons: 2 })
        await settled()
        expect(dialog('extension')).toBeNull()
        fireEvent.pointerUp(target, { pointerType: 'mouse', button: 2 })
        fireEvent.contextMenu(target)
        await settled()
        expect(menuItem('rename')).not.toBeNull()
        expect(dialog('extension')).toBeNull()
        fireEvent.keyDown(screen.getByRole('menu'), { key: 'Tab' })
        await waitFor(() => expect(dialog('extension')).not.toBeNull())
      })

      it("Rename in the row's own menu goes back to the field with what was typed; on another row it is sent and that row's field opens", async () => {
        await naming('c.md')
        pressOn(more('m/b.md'))
        await settled()
        expect(field()).toBeNull()
        await act(async () => void fireEvent.click(menuItem('rename')))
        await settled()
        await settled()
        expect(field()!.value).toBe('c.md')
        expect(document.activeElement).toBe(field())
        expect(sent()).toEqual([])
        pressOn(more('m/a.yaml'))
        await settled()
        await act(async () => void fireEvent.click(menuItem('rename')))
        await settled()
        await settled()
        expect(sent()).toEqual([{ path: 'm/b.md', name: 'c.md', root_generation: 1n }])
        expect(rowOf('m/a.yaml').contains(field())).toBe(true)
      })

      it('a refused name says so only after the click: no notice line moves the rows under the button', async () => {
        refuse()
        const { actions } = await naming('c.md')
        const target = rowOf('m/a.yaml')
        holdOn(target)
        await settled()
        expect(sent()).toEqual([])
        expect(notice()).toBeNull()
        letGo(target)
        await settled()
        await waitFor(() => expect(notice()).toBe('Could not rename b.md: the name c.md is already used'))
        expect(actions.select).toHaveBeenLastCalledWith(['m/a.yaml'], ['preset'])
      })

      it("nor does the refusal of an Enter's rename that is answered while the button is held", async () => {
        let no: () => void = () => {}
        rename = args => new Promise(resolve => (no = () => resolve(renameAnswer(args.path as string, args.name as string, { status: 'conflict', code: 'name-exists', args: {} }))))
        await naming('c.md')
        await enter()
        const target = rowOf('m/a.yaml')
        holdOn(target)
        await act(async () => no())
        await settled()
        expect(notice()).toBeNull()
        letGo(target)
        await waitFor(() => expect(notice()).toContain('Could not rename b.md'))
      })

      it('the selection of the click stays, and one of the renamed row goes with it', async () => {
        const { actions } = await naming('c.md')
        pressOn(rowOf('m/a.yaml'))
        await settled()
        await waitFor(() => expect(sent()).toHaveLength(1))
        await settled()
        expect(actions.select).toHaveBeenLastCalledWith(['m/a.yaml'], ['preset'])
        f2('m/skill')
        await settled()
        half('skill2')
        actions.select.mockClear()
        pressOn(rowOf('m/skill'))
        await waitFor(() => expect(actions.select).toHaveBeenLastCalledWith(['m/skill2'], ['skill']))
      })

      it.each([
        ['let go elsewhere, without a click', (el: HTMLElement) => fireEvent.pointerUp(el, { pointerType: 'mouse' })],
        ['cancelled', (el: HTMLElement) => fireEvent.pointerCancel(el)],
        ['whose release the system took', (el: HTMLElement) => fireEvent.pointerMove(el, { pointerType: 'mouse', buttons: 0 })],
      ])('a press %s ends too', async (_what, over) => {
        await naming('c.md')
        holdOn(rowOf('m/a.yaml'))
        await settled()
        fireEvent.pointerMove(rowOf('m/a.yaml'), { pointerType: 'mouse', buttons: 1 })
        await settled()
        expect(sent()).toEqual([])
        over(document.body)
        await settled()
        expect(sent()).toHaveLength(1)
      })

      it('a drag ends with its drop, not with the cancel as it starts', async () => {
        await naming('c.md')
        const target = rowOf('m/a.yaml')
        holdOn(target)
        fireEvent.dragStart(target)
        fireEvent.pointerCancel(target)
        await settled()
        expect(sent()).toEqual([])
        fireEvent.dragEnd(target)
        await settled()
        expect(sent()).toHaveLength(1)
      })

      it('the pane goes with the press: what was typed is still sent', async () => {
        const { unmount } = await naming('c.md')
        pressOn(filter())
        await settled()
        expect(sent()).toEqual([])
        unmount()
        await settled()
        expect(sent()).toHaveLength(1)
      })

      it('a finger: the tap selects the folder, does not enter it, and the question comes after it', async () => {
        mainPointer('finger')
        try {
          const { actions } = await naming('b.txt')
          tap(rowOf('m/v1.2'), 1000)
          expect(actions.select).toHaveBeenLastCalledWith(['m/v1.2'], ['folder'])
          expect(actions.navigate).not.toHaveBeenCalled()
          expect(dialog('extension')).toBeNull()
          await waitFor(() => expect(dialog('extension')).not.toBeNull())
        } finally {
          mainPointer('mouse')
        }
      })

      it('a finger that scrolls the list, or is lifted before the mouse events of its tap, leaves the field alone', async () => {
        await naming('c.md')
        const target = rowOf('m/a.yaml')
        for (const over of ['pointerCancel', 'pointerUp'] as const) {
          fireEvent.pointerDown(target, { pointerType: 'touch', pointerId: 7 })
          fireEvent[over](target, { pointerType: 'touch', pointerId: 7 })
          await settled()
          expect(document.activeElement).toBe(field())
        }
        expect(sent()).toEqual([])
      })
    })

    describe('a press or key that takes the pane from the screen', () => {
      /** Tells the size of the list's box as a browser does: a hidden tab has none. */
      let resized: Set<() => void>
      beforeEach(() => {
        __resetKeyFailuresForTest()
        resized = new Set()
        vi.stubGlobal(
          'ResizeObserver',
          class {
            constructor(private readonly told: () => void) {}
            observe() {
              resized.add(this.told)
            }
            unobserve() {}
            disconnect() {
              resized.delete(this.told)
            }
          },
        )
      })
      afterEach(() => vi.unstubAllGlobals())
      /** The tab goes, as Chromium does it: the box without a size, then the focus out of what is not drawn. */
      function hide(pane: { showTab: (shown: boolean) => void }, { focusGoes = true } = {}) {
        pane.showTab(false)
        Object.defineProperty(body(), 'clientHeight', { configurable: true, value: 0 })
        act(() => resized.forEach(told => told()))
        if (focusGoes) act(() => (document.activeElement as HTMLElement).blur())
      }
      /** A tab of the title row, which switches as the button goes down. */
      function tabHead(): HTMLElement {
        const el = document.createElement('div')
        document.body.append(el)
        return el
      }
      afterEach(() => document.querySelectorAll('body > div:empty').forEach(el => el.remove()))
      const bands = () => keyFailures().map(f => f.message)
      /** References and drafts that stay behind a rename that goes through. */
      const leaveSome = () => {
        drafts.refuseNext('draft_apply_map', 'invalid-argument', 'map refused')
        rename = async args => ({ ...renamedAs(args), skipped: [{ path: 'm/p.yaml', code: 'rev-mismatch', args: { why: 'changed' } }] })
      }
      const LEFT = 'Some references still name the old path:\nm/p.yaml: changed\nUnsaved drafts still name the old paths: map refused'

      it('what did not follow a rename made while the tab goes is told on a band of the window, not as a failure', async () => {
        leaveSome()
        const pane = await naming('c.md')
        const tab = tabHead()
        holdOn(tab)
        hide(pane)
        letGo(tab)
        await waitFor(() => expect(keyFailures()).toMatchObject([{ commandId: LIBRARY_COMMANDS.rename, done: 'c.md', message: LEFT }]))
        expect(notice()).toBeNull()
      })

      it('the same with the slot closed', async () => {
        leaveSome()
        const { unmount } = await naming('c.md')
        holdOn(tabHead())
        unmount()
        await waitFor(() => expect(keyFailures()).toMatchObject([{ commandId: LIBRARY_COMMANDS.rename, done: 'c.md', message: LEFT }]))
      })

      it.each([
        ['before the browser took the focus from the field', false],
        ['after it', true],
      ])('another tab, released %s: the name is sent, once', async (_what, focusGoes) => {
        const pane = await naming('c.md')
        const tab = tabHead()
        // The head is no place for the focus and can be dragged: the press alone leaves it where it is here.
        fireEvent.pointerDown(tab, { pointerType: 'mouse', buttons: 1 })
        hide(pane, { focusGoes })
        await settled()
        expect(sent()).toEqual([])
        letGo(tab)
        await settled()
        await settled()
        expect(sent()).toEqual([{ path: 'm/b.md', name: 'c.md', root_generation: 1n }])
        expect(field()).toBeNull()
      })

      it('another tab, with a changed extension: the question comes over it, and the focus goes back to that tab', async () => {
        const pane = await naming('b.txt')
        const tab = tabHead()
        holdOn(tab)
        hide(pane)
        const inOther = document.createElement('button')
        document.body.append(inOther)
        inOther.focus()
        await settled()
        letGo(tab)
        await waitFor(() => expect(dialog('extension')).not.toBeNull())
        await press('extension-confirm')
        await settled()
        expect(sent()).toHaveLength(1)
        expect(document.activeElement).toBe(inOther)
        inOther.remove()
      })

      it('a refusal while the tab is hidden is told on a band of the window', async () => {
        refuse()
        const pane = await naming('c.md')
        const tab = tabHead()
        holdOn(tab)
        hide(pane)
        letGo(tab)
        await waitFor(() => expect(bands()).toEqual(['b.md: the name c.md is already used']))
        expect(notice()).toBeNull()
      })

      it.each([
        ['a new name is sent', 'c.md', 1, []],
        ['a changed extension is told as not renamed', 'b.txt', 0, ['b.md: the library was closed before it could be confirmed']],
      ])('the slot closes while the button is held: %s', async (_what, typed, renames, told) => {
        const { unmount } = await naming(typed)
        holdOn(tabHead())
        unmount()
        await settled()
        await settled()
        expect(sent()).toHaveLength(renames)
        expect(bands()).toEqual(told)
      })

      /** A key the keymap takes, whose command acts later. */
      function takenKey(key: string) {
        const take = (e: Event) => e.preventDefault()
        // The keymap's listener is there before the pane's.
        const input = field()!
        const e = new KeyboardEvent('keydown', { key, ctrlKey: true, bubbles: true, cancelable: true })
        take(e)
        Object.defineProperty(e, 'defaultPrevented', { value: true })
        act(() => void input.dispatchEvent(e))
      }

      it('Ctrl+2 hides the tab a moment later: the name is sent, once', async () => {
        const pane = await naming('c.md')
        takenKey('2')
        await settled()
        expect(field()).not.toBeNull()
        hide(pane)
        await settled()
        expect(sent()).toHaveLength(1)
      })

      it('Ctrl+W closes the slot a moment later: the name is sent, once', async () => {
        const { unmount } = await naming('c.md')
        takenKey('w')
        await settled()
        unmount()
        await settled()
        expect(sent()).toHaveLength(1)
      })

      it('a dialog that key opened gives the focus back to the field, nothing is sent', async () => {
        await naming('half')
        takenKey('w')
        await settled()
        const { unmount } = render(
          <Modal testId="ask" labelledBy="t" onBack="must-answer">
            <p id="t">Close?</p>
          </Modal>,
        )
        await settled()
        unmount()
        await settled()
        expect(sent()).toEqual([])
        expect(field()!.value).toBe('half')
      })

      it('F5 stays in the field: a program that takes the focus next sends nothing', async () => {
        await naming('half')
        expect(fireEvent.keyDown(field()!, { key: 'F5' })).toBe(false)
        await settled()
        act(() => search().focus())
        await settled()
        expect(sent()).toEqual([])
        expect(field()!.value).toBe('half')
      })

      it('an agent that hides the tab sends nothing: the field is there with its text for the return, whatever the person does meanwhile', async () => {
        const pane = await naming('half')
        const input = field()!
        hide(pane)
        await settled()
        pressOn(tabHead())
        fireEvent.keyDown(document.body, { key: 'x' })
        await settled()
        expect(sent()).toEqual([])
        expect(field()).toBe(input)
        expect(input.value).toBe('half')
        pane.showTab(true)
        expect(field()).toBe(input)
      })
    })

    it('an inline form that takes Back is no menu: the name does not wait for it', async () => {
      const InlineForm = () => {
        useBackLayer(() => {})
        return <button type="button">form</button>
      }
      await naming('c.md')
      const target = screen.getByRole('button', { name: 'Filter' })
      holdOn(rowOf('m/a.yaml'))
      render(<InlineForm />)
      letGo(rowOf('m/a.yaml'))
      await settled()
      expect(sent()).toHaveLength(1)
      expect(target.isConnected).toBe(true)
    })

    it('a popup the press opened is waited for', async () => {
      await naming('c.md')
      holdOn(rowOf('m/a.yaml'))
      const popup = document.createElement('div')
      document.body.append(popup)
      const release = registerOpenPopup(popup, () => {})
      const Layer = () => {
        useBackLayer(() => {})
        return null
      }
      const { unmount } = render(<Layer />)
      letGo(rowOf('m/a.yaml'))
      await settled()
      expect(sent()).toEqual([])
      // As a menu goes: its layer first, its element with it.
      unmount()
      popup.remove()
      await settled()
      await settled()
      release()
      expect(sent()).toHaveLength(1)
    })

    describe('a new name the library does not know', () => {
      /** The daemon after `b.md` became a `.txt`: no list has it and no read finds it. */
      async function renamedOut(path: string, name: string, all = ROWS) {
        let rows = all
        listAnswer = async () => answer(rows, [{ path: 'm/v1.2', name: 'v1.2' }])
        rename = async args => {
          rows = all.filter(r => r.path !== path)
          return renamedAs(args)
        }
        const pane = await shown({ selection: [path] })
        f2(path)
        await type(name)
        return pane
      }

      it('nothing is selected, and the list has the focus on the next row', async () => {
        const { actions } = await renamedOut('m/b.md', 'b.txt')
        await press('extension-confirm')
        expect(sent()).toHaveLength(1)
        await waitFor(() => expect(rowOf('m/b.md')).toBeUndefined())
        expect(actions.select).toHaveBeenLastCalledWith([], [])
        const rows = rowPaths()
        // b.md stood between a.yaml and hooks.json.
        expect(rowOf('m/hooks.json').hasAttribute('data-focused')).toBe(true)
        expect(rows.indexOf('m/hooks.json') - rows.indexOf('m/a.yaml')).toBe(1)
        expect(document.activeElement).toBe(body())
        expect(notice()).toBeNull()
      })

      it('on the last row the focus goes to the one before', async () => {
        await renamedOut('m/hooks.json', 'old.json', ROWS.slice(0, 5))
        await waitFor(() => expect(rowOf('m/hooks.json')).toBeUndefined())
        expect(rowOf('m/b.md').hasAttribute('data-focused')).toBe(true)
      })

      it('a read that fails another way keeps the new name selected', async () => {
        const bus = daemon.busCommand.getMockImplementation()!
        daemon.busCommand.mockImplementation(async (command, args) => {
          if (command === 'library.read') throw new OutcomeUnknownError('lost')
          return bus(command, args)
        })
        const { actions } = await naming('c.md')
        await enter()
        expect(actions.select).toHaveBeenLastCalledWith(['m/c.md'], ['instruction'])
      })
    })

    describe("the list's scroll bar", () => {
      /** The list's box 300 px wide with a scroll bar of 15 at its right; jsdom lays nothing out. */
      function withScrollbar() {
        body().style.overflowY = 'auto'
        for (const [name, value] of [['offsetWidth', 300], ['clientWidth', 285]] as const) Object.defineProperty(body(), name, { configurable: true, value })
      }

      it('dragged with a half-typed name: the field keeps the focus and nothing is sent, also when a program takes the focus next', async () => {
        await naming('half')
        withScrollbar()
        holdOn(body(), { clientX: 290 })
        expect(document.activeElement).toBe(field())
        fireEvent.scroll(body())
        fireEvent.pointerUp(body(), { pointerType: 'mouse', clientX: 290 })
        await settled()
        expect(field()!.value).toBe('half')
        act(() => search().focus())
        await settled()
        expect(sent()).toEqual([])
        expect(field()!.value).toBe('half')
      })

      it('a press on the empty space beside it is elsewhere', async () => {
        await naming('c.md')
        withScrollbar()
        holdOn(body(), { clientX: 100 })
        letGo(body())
        await settled()
        expect(sent()).toHaveLength(1)
      })
    })

    describe("a skill whose SKILL.md gives another name than its folder's", () => {
      beforeEach(() => {
        listAnswer = async () => answer([row('m/b.md', 'Instruction'), row('m/skilld2', 'Skill', { name: 'skilld' })])
      })

      it("the row shows its name, the field its folder's; that name back to the shown one is a rename", async () => {
        await shown()
        expect(rowOf('m/skilld2').textContent).toContain('skilld')
        expect(rowOf('m/skilld2').textContent).not.toContain('skilld2')
        f2('m/skilld2')
        expect(field()!.value).toBe('skilld2')
        expect([field()!.selectionStart, field()!.selectionEnd]).toEqual([0, 7])
        await type('skilld')
        expect(sent()).toEqual([{ path: 'm/skilld2', name: 'skilld', root_generation: 1n }])
      })

      it("the folder's name unchanged sends nothing, and a refusal names the folder", async () => {
        await shown()
        f2('m/skilld2')
        await type('skilld2')
        expect(sent()).toEqual([])
        refuse()
        f2('m/skilld2')
        await type('b.md')
        expect(refusalOf(field()!)).toBe('Could not rename skilld2: the name b.md is already used')
      })

      it('New counts past the folder names on disk', async () => {
        listAnswer = async () => answer([row('m/b.md', 'Instruction'), row('m/New folder', 'Skill', { name: 'review' })])
        await shown()
        fireEvent.contextMenu(body())
        fireEvent.mouseEnter(document.querySelector('[data-library-list-menu-container="new"]')!)
        await act(async () => void fireEvent.click(menuItem('folder')))
        expect(daemon.busCommand).toHaveBeenCalledWith('library.newFolder', { parent: 'm', name: 'New folder (2)', root_generation: 1n })
      })
    })

    describe('the reason a name was refused', () => {
      const box = () => document.querySelector<HTMLElement>('[data-field-error-box]')
      async function refused() {
        refuse()
        const pane = await naming('c.md')
        await enter()
        expect(refusalOf(field()!)).toBe('Could not rename b.md: the name c.md is already used')
        return pane
      }

      it('is in a box over the page, not in the row, and goes with the next letter typed or the field', async () => {
        await refused()
        expect(box()!.textContent).toBe('Could not rename b.md: the name c.md is already used')
        expect(rowOf('m/b.md').contains(box())).toBe(false)
        half('d.md')
        expect(box()).toBeNull()
        expect(field()!.hasAttribute('aria-invalid')).toBe(false)
        await enter()
        expect(box()).not.toBeNull()
        fireEvent.keyDown(field()!, { key: 'Escape' })
        expect(box()).toBeNull()
      })

      it('a press on it leaves the field and the row as they are', async () => {
        const { actions } = await refused()
        actions.select.mockClear()
        pressOn(box()!)
        await settled()
        fireEvent.doubleClick(box()!)
        expect(fireEvent.contextMenu(box()!)).toBe(false)
        expect(document.activeElement).toBe(field())
        expect(sent()).toHaveLength(1)
        expect(actions.select).not.toHaveBeenCalled()
        expect(screen.queryByRole('menu')).toBeNull()
      })
    })
  })

  it('a rename answered after the person selected another row leaves that selection', async () => {
    let settle: (answer: unknown) => void = () => {}
    rename = args => new Promise(resolve => (settle = () => resolve(renamedAs(args))))
    const { actions } = await shown()
    f2('m/b.md')
    await type('c.md')
    fireEvent.click(rowOf('m/a.yaml'))
    await act(async () => settle(null))
    expect(actions.select).toHaveBeenLastCalledWith(['m/a.yaml'], ['preset'])
    expect(rowOf('m/a.yaml').hasAttribute('data-focused')).toBe(true)
  })

  it('a renamed item a search no longer shows leaves the focus on the list', async () => {
    listAnswer = async ({ query }) => (query && sent().length > 0 ? answer([]) : answer([row('m/b.md', 'Instruction')]))
    await shown()
    fireEvent.change(screen.getByRole('searchbox', { name: 'Search' }), { target: { value: 'b' } })
    await waitFor(() => expect(screen.getByRole('columnheader', { name: 'Location' })).toBeTruthy())
    f2('m/b.md')
    await type('zzz.md')
    await waitFor(() => expect(rowPaths()).toEqual([]))
    expect(document.activeElement).toBe(body())
  })
})

describe('LibraryListPane — delete (S90, ADR-0581)', () => {
  type Plan = LibraryDeletePlanOk['plan']
  const NOTHING: Plan = { presets: [], agents: [], new_agent_preset: null, default_slot: [], new_agent_preset_unset: false, roles: [] }
  const ROWS = [row('m/a.yaml', 'Preset'), row('m/b.md', 'Instruction'), row('m/c.md', 'Instruction'), row('m/d.md', 'Instruction')]
  /** The library of the fake daemon: `plans` = who refers to a path, `fails` = why a path cannot go, `generation` = the mounts' now. */
  let rows: Row[]
  let folders: LibraryListOk['folders']
  let plans: Record<string, Partial<Plan>>
  let fails: Record<string, { code: string; args: unknown }>
  let generation: bigint
  let dispose: (() => void) | null = null
  let drafts: ReturnType<typeof installFakeDraftShell>
  let errors: ReturnType<typeof vi.spyOn>

  const refused = (word: string, args: unknown = {}) => new BusCommandError({ code: 'CONFLICT', message: `library: ${word}`, args: { code: word, args } })
  /** What the daemon foresees: a row per path, and the plan and digest of exactly this list (`plan_delete`, asset-library crate). */
  function foreseen(paths: string[]): LibraryDeletePlanOk {
    const inside = (path: string) => paths.some(at => at !== path && path.startsWith(`${at}/`))
    const items = paths.map((path): LibraryDeletePlanOk['items'][number] => {
      if (inside(path)) return { path, would: 'skip', reason: { code: 'inside-given-folder', args: {} }, plan: null }
      const plan = plans[path] === undefined ? null : { ...NOTHING, ...plans[path] }
      return fails[path] === undefined ? { path, would: 'delete', reason: null, plan } : { path, would: 'fail', reason: { ...fails[path], line: null }, plan }
    })
    const own = items.flatMap(item => item.plan ?? [])
    const plan: Plan = {
      presets: [...new Set(own.flatMap(p => p.presets))],
      agents: own.flatMap(p => p.agents),
      new_agent_preset: own.find(p => p.new_agent_preset)?.new_agent_preset ?? null,
      default_slot: own.flatMap(p => p.default_slot),
      new_agent_preset_unset: own.some(p => p.new_agent_preset_unset),
      roles: own.flatMap(p => p.roles),
    }
    return { items, plan, plan_digest: JSON.stringify([paths, plan]) }
  }
  function remove(args: LibraryDeleteArgs): LibraryDeleteOk {
    const { items, plan, plan_digest } = foreseen(args.paths)
    const same = JSON.stringify(plan) === JSON.stringify(NOTHING)
    if (!same && (!args.yes || (args.detach_refs && args.plan_digest !== plan_digest))) throw refused('delete-unconfirmed', { plan, plan_digest })
    const gone = items.filter(item => item.would === 'delete').map(item => item.path)
    const markers = rows.filter(r => gone.includes(r.path) && (r.kind === 'SkillFile' || r.kind === 'HookFile')).map(r => r.path)
    const stays = (path: string) => !gone.some(at => path === at || path.startsWith(`${at}/`))
    rows = rows.filter(r => stays(r.path))
    folders = folders.filter(f => stays(f.path))
    return {
      items: items.map(({ path, would, reason }) =>
        would === 'delete'
          ? { path, status: 'done', trashed: { mount: 'm', bundle: 'x', path: path.slice(2) }, code: null, args: null }
          : { path, status: would === 'skip' ? 'skipped' : 'failed', trashed: null, code: reason!.code, args: reason!.args },
      ),
      detached: args.detach_refs ? gone : [],
      detached_exact: args.detach_refs ? markers.map(path => path.slice(0, path.lastIndexOf('/'))) : [],
      written: args.detach_refs ? plan.presets : [],
      skipped: [],
      agents: [],
      stopped: null,
      new_agent_preset: null,
    }
  }
  let onPlan: (args: LibraryDeletePlanArgs) => Promise<unknown>
  let onDelete: (args: LibraryDeleteArgs) => Promise<unknown>
  beforeEach(() => {
    __resetKeyFailuresForTest()
    errors = vi.spyOn(console, 'error').mockImplementation(() => {})
    drafts = installFakeDraftShell()
    dispose = installKeybindings()
    rows = ROWS
    folders = []
    plans = {}
    fails = {}
    generation = 1n
    onPlan = async args => foreseen(args.paths)
    onDelete = async args => remove(args)
    listAnswer = async () => answer(rows, folders)
    daemon.busCommand.mockImplementation(async (name, args) => {
      if (name === 'library.list') return listAnswer(args as Parameters<typeof listAnswer>[0])
      if (name === 'library.status') return STATUS
      if (name === 'library.read') return readAnswer(args)
      if (name === 'library.rename') return renamedAs(args)
      if (name === 'library.deletePlan' || name === 'library.delete') {
        if ((args as { root_generation: bigint }).root_generation !== generation) throw refused('root-generation-stale', { given: 1, current: 2 })
        return name === 'library.delete' ? onDelete(args as LibraryDeleteArgs) : onPlan(args as LibraryDeletePlanArgs)
      }
      return {}
    })
  })
  afterEach(() => {
    dispose?.()
    dispose = null
    removeFakeDraftShell()
    errors.mockRestore()
  })

  const calls = (name: string) => daemon.busCommand.mock.calls.filter(([n]) => n === name).map(([, a]) => a as Record<string, unknown>)
  const planned = () => calls('library.deletePlan').map(args => args.paths)
  const sent = () => calls('library.delete')
  const notice = () => document.querySelector('[data-library-list-notice]')?.textContent ?? null
  const box = () => screen.queryByTestId('library-delete-overlay')
  const names = () => screen.getByTestId('library-delete-names')
  const buttons = () => [...box()!.querySelectorAll('button')].map(b => b.textContent)
  const press = async (id: string) => {
    await act(async () => pressButton(screen.getByTestId(`library-delete-${id}`)))
    await settled()
  }
  const chosen = () => [...document.querySelectorAll('[aria-selected="true"]')].map(r => r.getAttribute('data-library-list-row'))
  const focusedRow = () => document.querySelector('[data-focused]')?.getAttribute('data-library-list-row') ?? null
  /** The pane with the shell's side of the selection: a `select` comes back as the view's. */
  async function shown(over: Partial<LibraryViewState> = {}, status?: LibraryPaneProps['status']) {
    const pane = renderPane(over, status)
    let view = over
    const show = (next: Partial<LibraryViewState>, s?: LibraryPaneProps['status']) => pane.rerender((view = { ...view, ...next }), s)
    pane.actions.select.mockImplementation(async (selection, selection_kinds) => {
      await Promise.resolve()
      act(() => show({ selection, selection_kinds }))
    })
    await waitFor(() => expect(rowPaths().length).toBeGreaterThan(0))
    return { ...pane, show }
  }
  const del = (init: KeyboardEventInit = {}) => fireEvent.keyDown(document.activeElement!, { key: 'Delete', ...init })
  /** Clicks the rows — the first alone, the others with Ctrl — then Del with the focus on the list. */
  async function delOn(...paths: string[]) {
    paths.forEach((path, i) => fireEvent.click(rowOf(path), { ctrlKey: i > 0 }))
    body().focus()
    del()
    await settled()
  }
  /** Holds the plans until the returned release. */
  function holdPlan() {
    let release = () => {}
    const held = new Promise<void>(resolve => (release = resolve))
    onPlan = async args => {
      await held
      return foreseen(args.paths)
    }
    return async () => {
      await act(async () => release())
      await settled()
    }
  }
  /** Presses until the shared dialog takes it: one that follows another holds its first second. */
  const pressOnceHeld = (id: string, taken: () => void) =>
    waitFor(
      async () => {
        await press(id)
        taken()
      },
      { timeout: 3000 },
    )

  describe('without anything that refers to it', () => {
    it('one item: its name, where it goes, Cancel the default and a red Delete; nothing is sent before a press', async () => {
      await shown()
      await delOn('m/b.md')
      expect(box()!.querySelector('h2')!.textContent).toBe('Delete “b.md”?')
      expect(box()!.textContent).toContain('It is moved to the .trash folder of its library folder.')
      expect(buttons()).toEqual(['Cancel', 'Delete'])
      expect(document.activeElement).toBe(screen.getByTestId('library-delete-cancel'))
      expect(screen.getByTestId('library-delete-confirm').dataset.danger).toBe('')
      expect(screen.queryByTestId('library-delete-names')).toBeNull()
      expect(box()!.textContent).not.toContain('Do not ask me again')
      expect(sent()).toEqual([])
    })

    it('Cancel, Esc and Enter on the question delete nothing and give the focus back to the list', async () => {
      const { actions } = await shown()
      const answers = [
        () => press('cancel'),
        () => fireEvent.keyDown(document.activeElement!, { key: 'Escape' }),
        () => fireEvent.keyDown(document.activeElement!, { key: 'Enter' }),
      ]
      for (const answerIt of answers) {
        resetModalCloseForTest()
        await delOn('m/b.md')
        const selects = actions.select.mock.calls.length
        await act(async () => void (await answerIt()))
        await settled()
        expect(box()).toBeNull()
        expect(document.activeElement).toBe(body())
        expect(actions.select).toHaveBeenCalledTimes(selects)
      }
      expect(sent()).toEqual([])
      expect(chosen()).toEqual(['m/b.md'])
    })

    it('Delete sends the paths and the generation, with no yes; the next row is then selected and has the focus', async () => {
      await shown()
      await delOn('m/b.md')
      await press('confirm')
      expect(sent()).toEqual([{ paths: ['m/b.md'], root_generation: 1n }])
      await waitFor(() => expect(rowPaths()).toEqual(['m/a.yaml', 'm/c.md', 'm/d.md']))
      expect(chosen()).toEqual(['m/c.md'])
      expect(focusedRow()).toBe('m/c.md')
      expect(document.activeElement).toBe(body())
      expect(notice()).toBeNull()
    })

    it.each([
      ['the last rows: the one before them', ['m/d.md', 'm/c.md'], 'm/b.md'],
      ['rows apart: the next of the focused one', ['m/a.yaml', 'm/c.md'], 'm/d.md'],
      ['all of them: the list alone', ['m/a.yaml', 'm/b.md', 'm/c.md', 'm/d.md'], null],
    ])('the focus after %s', async (_what, paths, next) => {
      await shown()
      await delOn(...paths)
      await press('confirm')
      await waitFor(() => expect(rowPaths()).toHaveLength(4 - paths.length))
      expect(chosen()).toEqual(next === null ? [] : [next])
      expect(focusedRow()).toBe(next)
      expect(document.activeElement).toBe(body())
    })

    it('Shift+Del asks the same', async () => {
      await shown()
      fireEvent.click(rowOf('m/b.md'))
      body().focus()
      del({ shiftKey: true })
      await settled()
      expect(buttons()).toEqual(['Cancel', 'Delete'])
      expect(box()!.textContent).toContain('.trash')
    })
  })

  describe('what the question names', () => {
    it('several: each by name in the order of the list; a folder and a skill with everything in it, a path inside a chosen folder not again', async () => {
      folders = [{ path: 'm/sub', name: 'sub' }]
      rows = [...ROWS, row('m/review-old', 'Skill', { name: 'review' })]
      await shown()
      await delOn('m/b.md', 'm/sub', 'm/review-old')
      expect(box()!.querySelector('h2')!.textContent).toBe('Delete 3 items?')
      expect([...names().children].map(el => el.textContent)).toEqual(['review review-old and everything in it', 'sub and everything in it', 'b.md'])
      expect(box()!.textContent).toContain('They are moved to the .trash folder of their library folder.')
    })

    it('one folder says that everything in it goes', async () => {
      folders = [{ path: 'm/sub', name: 'sub' }]
      await shown()
      await delOn('m/sub')
      expect(box()!.querySelector('h2')!.textContent).toBe('Delete “sub”?')
      expect(names().textContent).toBe('sub and everything in it')
    })

    it("a skill whose SKILL.md gives another name than its folder's: the shown name first, the one on disk dimmer after it", async () => {
      rows = [row('m/review-old', 'Skill', { name: 'review' })]
      await shown()
      await delOn('m/review-old')
      expect(box()!.querySelector('h2')!.textContent).toBe('Delete “review”?')
      expect(names().textContent).toBe('review review-old and everything in it')
      expect(names().querySelector('.text-muted')!.textContent).toBe(' review-old')
    })

    it('two rows that show one name: with their paths', async () => {
      rows = [row('m/review', 'Skill', { name: 'review' }), row('m/review-old', 'Skill', { name: 'review' })]
      await shown()
      await delOn('m/review', 'm/review-old')
      expect([...names().children].map(el => el.textContent).sort()).toEqual(['m/review and everything in it', 'review m/review-old and everything in it'])
    })

    it('more than ten: ten and the number of the rest, and every one with a referrer', async () => {
      rows = Array.from({ length: 14 }, (_, i) => row(`m/n${String(i + 10)}.md`, 'Instruction'))
      plans = { 'm/n23.md': { presets: ['m/p.yaml'] } }
      await shown()
      fireEvent.click(rowOf('m/n10.md'))
      body().focus()
      fireEvent.keyDown(body(), { key: 'a', ctrlKey: true })
      del()
      await settled()
      expect(box()!.querySelector('h2')!.textContent).toBe('Delete 14 items?')
      const lines = [...names().children].map(el => el.textContent)
      expect(lines).toHaveLength(12)
      expect(lines[9]).toBe('n19.md')
      expect(lines[10]).toBe('n23.mdPresets 1m/p.yaml')
      expect(lines[11]).toBe('and 3 more')
    })

    it('search hits: with their path where they share a name or lie in a subfolder', async () => {
      rows = [row('m/b.md', 'Instruction'), row('m/x/b.md', 'Instruction'), row('m/x/c.md', 'Instruction'), row('m/e.md', 'Instruction')]
      await shown()
      fireEvent.change(screen.getByRole('searchbox', { name: 'Search' }), { target: { value: 'm' } })
      await waitFor(() => expect(screen.getByRole('columnheader', { name: 'Location' })).toBeTruthy())
      await delOn('m/b.md', 'm/x/b.md', 'm/x/c.md', 'm/e.md')
      expect([...names().children].map(el => el.textContent)).toEqual(['m/b.md', 'm/x/b.md', 'm/x/c.md', 'e.md'])
      await press('cancel')
      resetModalCloseForTest()
      await delOn('m/x/c.md')
      expect(names().textContent).toBe('m/x/c.md')
    })

    it('a shipped file: what "Restore deleted defaults" brings back', async () => {
      rows = [row('m/a.md', 'Instruction', { default_state: 'edited' }), row('m/b.md', 'Instruction')]
      await shown()
      await delOn('m/a.md')
      expect(box()!.textContent).toContain('“Restore deleted defaults” brings the shipped version back, not edits.')
      await press('cancel')
      resetModalCloseForTest()
      await delOn('m/b.md')
      expect(box()!.textContent).not.toContain('shipped')
    })
  })

  describe('with something that refers to it', () => {
    const used = { presets: ['m/p.yaml', 'm/q.yaml'], agents: [{ id: '1', name: 'builder' }] }

    it('one item: every referrer in a row, three buttons, Cancel the default', async () => {
      plans = { 'm/b.md': used }
      await shown()
      await delOn('m/b.md')
      expect(box()!.textContent).toContain('3 items reference it.')
      expect([...screen.getByTestId('library-referrers').querySelectorAll('li')].map(li => li.textContent)).toEqual(['m/p.yaml', 'm/q.yaml', 'builder'])
      expect(buttons()).toEqual(['Move and remove references too', 'Cancel', 'Delete anyway'])
      expect(document.activeElement).toBe(screen.getByTestId('library-delete-cancel'))
      expect(screen.getByTestId('library-delete-confirm').dataset.danger).toBe('')
    })

    it('several: the referrers under the item they refer to, the count over all', async () => {
      plans = { 'm/b.md': { presets: ['m/p.yaml', 'm/q.yaml'] }, 'm/c.md': { presets: ['m/p.yaml'] } }
      await shown()
      await delOn('m/a.yaml', 'm/b.md', 'm/c.md')
      expect(box()!.textContent).toContain('2 items reference them.')
      expect([...names().children].map(el => [el.firstChild!.textContent, ...[...el.querySelectorAll('li')].map(li => li.textContent)])).toEqual([
        ['a.yaml'],
        ['b.md', 'm/p.yaml', 'm/q.yaml'],
        ['c.md', 'm/p.yaml'],
      ])
    })

    it('Delete anyway keeps the references: a plain yes, without a digest', async () => {
      plans = { 'm/b.md': used }
      await shown()
      await delOn('m/b.md')
      await press('confirm')
      expect(sent()).toEqual([{ paths: ['m/b.md'], root_generation: 1n, yes: true }])
      expect(chosen()).toEqual(['m/c.md'])
    })

    it('Move and remove references too sends the digest of the plan shown', async () => {
      plans = { 'm/b.md': used }
      await shown()
      await delOn('m/b.md')
      const { plan_digest } = foreseen(['m/b.md'])
      await press('alternative')
      expect(sent()).toEqual([{ paths: ['m/b.md'], root_generation: 1n, yes: true, detach_refs: true, plan_digest }])
    })

    it('a preset that new agents get: the setting is reset with the references', async () => {
      plans = { 'm/a.yaml': { new_agent_preset: { path: 'm/a.yaml', detach_resets_to: 'built-in/presets/default.yaml' } } }
      await shown()
      await delOn('m/a.yaml')
      expect(box()!.textContent).toContain('1 item references it.')
      expect(screen.getByTestId('library-referrers').textContent).toBe('Preset attached to new agents')
      expect(box()!.textContent).toContain('Removing the references resets “Preset attached to new agents” to Default (built-in).')
      expect(buttons()).toHaveLength(3)
    })

    it('the preset that new agents get is the one the setting would be reset to: nothing is said to be reset, and there is nothing to remove', async () => {
      const path = 'built-in/presets/default.yaml'
      rows = [row(path, 'Preset')]
      plans = { [path]: { new_agent_preset: { path: 'Built-in/presets/default.yaml', detach_resets_to: path } } }
      await shown({ folder: 'built-in/presets' })
      await delOn(path)
      expect(screen.getByTestId('library-referrers').textContent).toBe('Preset attached to new agents')
      expect(box()!.textContent).not.toContain('resets')
      expect(buttons()).toEqual(['Cancel', 'Delete anyway'])
      await press('confirm')
      expect(sent()).toEqual([{ paths: [path], root_generation: 1n, yes: true }])
    })

    it('only what no delete can remove: no middle button, the yes goes all the same', async () => {
      plans = { 'm/b.md': { default_slot: [{ id: '1', name: 'builder' }], new_agent_preset_unset: true, roles: [{ role: 'priming', path: 'm/b.md' }] } }
      await shown()
      await delOn('m/b.md')
      expect(buttons()).toEqual(['Cancel', 'Delete anyway'])
      for (const line of ['2 items reference it.', 'Default slot of 1 agent', 'Preset attached to new agents (not set)', 'The priming will not load until restored.']) {
        expect(box()!.textContent).toContain(line)
      }
      await press('confirm')
      expect(sent()).toEqual([{ paths: ['m/b.md'], root_generation: 1n, yes: true }])
    })

    it.each([
      ['m/review/SKILL.md', 'SkillFile', 'Without this file, the skill review disappears.'],
      ['m/stop/hooks.json', 'HookFile', 'Without this file, the hook stop disappears.'],
    ] as const)('%s alone: what is none any more', async (path, kind, line) => {
      rows = [row(path, kind)]
      plans = { [path]: { presets: ['m/p.yaml'] } }
      await shown({ folder: path.slice(0, path.lastIndexOf('/')) })
      await delOn(path)
      expect(box()!.textContent).toContain(line)
    })

    it('a referrer that came after the question: nothing goes, and it is asked again with it over the same paths', async () => {
      const { show } = await shown()
      await delOn('m/b.md', 'm/c.md')
      plans = { 'm/c.md': { presets: ['m/p.yaml'] } }
      act(() => show({ selection: ['m/d.md'], selection_kinds: ['instruction'] }))
      await press('confirm')
      expect(rows).toHaveLength(4)
      expect(box()!.textContent).toContain('The library changed in the meantime')
      expect(box()!.textContent).toContain('1 item references them.')
      await pressOnceHeld('alternative', () => expect(sent()).toHaveLength(2))
      expect(planned()).toEqual([
        ['m/b.md', 'm/c.md'],
        ['m/b.md', 'm/c.md'],
      ])
      expect(sent()[1]).toMatchObject({ paths: ['m/b.md', 'm/c.md'], root_generation: 1n, detach_refs: true })
      expect(rows.map(r => r.path)).toEqual(['m/a.yaml', 'm/d.md'])
    })

    it('a plan that changed under Move and remove references too is asked about again', async () => {
      plans = { 'm/b.md': { presets: ['m/p.yaml'] } }
      await shown()
      await delOn('m/b.md')
      plans = { 'm/b.md': used }
      await press('alternative')
      expect(rows).toHaveLength(4)
      expect(box()!.textContent).toContain('3 items reference it.')
    })

    it('the agents that cannot be changed now: said in words, nothing is gone', async () => {
      plans = { 'm/b.md': used }
      onDelete = async () => {
        throw new BusCommandError({ code: 'CONFLICT', message: 'library.delete: agent-profiles.json could not be read', retry: 'human' })
      }
      await shown()
      await delOn('m/b.md')
      await press('alternative')
      expect(notice()).toBe('Could not delete b.md: the references of the agents could not be removed, so nothing was deleted')
      expect(chosen()).toEqual(['m/b.md'])
    })

    it('references that could not be removed are told; the delete stands', async () => {
      plans = { 'm/b.md': used }
      onDelete = async args => ({
        ...remove(args),
        skipped: [{ path: 'team', code: 'library-unavailable', args: {} }],
        stopped: { path: 'm/q.yaml', code: 'library-write-failed', args: { why: 'Access is denied.' }, message: '' },
      })
      await shown()
      await delOn('m/b.md')
      await press('alternative')
      expect(notice()).toBe('Some references could not be removed:\nm/q.yaml: Access is denied.')
      expect(chosen()).toEqual(['m/c.md'])
    })
  })

  it('a reference fix that stopped at one file: everything it left is named, ten of a kind and the number of the rest', async () => {
    plans = { 'm/a.yaml': { presets: ['m/ro.yaml', 'm/zz.yaml'], agents: [{ id: '1', name: 'hanna' }] } }
    const presets = Array.from({ length: 12 }, (_, i) => `m/z${String(i + 10)}.yaml`)
    onDelete = async args => ({
      ...remove(args),
      stopped: { path: 'm/ro.yaml', code: 'library-write-failed', args: { why: 'Access is denied.' }, message: '' },
      unfixed: { presets, agents: [{ id: '1', name: 'hanna' }], new_agent_preset: true },
    })
    await shown()
    await delOn('m/a.yaml')
    await press('alternative')
    expect(notice()!.split('\n')).toEqual([
      'Some references could not be removed:',
      'm/ro.yaml: Access is denied.',
      `Presets not changed: ${presets.slice(0, 10).join(', ')}, and 2 more`,
      'Agents not changed: hanna',
      'Setting not changed: Preset attached to new agents',
    ])
  })

  describe('unsaved edits', () => {
    const list = instructionList
    /** An unsaved draft of the preset at `path` that holds `items`. */
    const draft = (path: string, ...items: string[]) => drafts.put('d', path, list(...items), { baseline: list() })

    it('of a preset that goes, also one inside a folder, are named as lost; another one is not', async () => {
      draft('m/A.yaml', 'm/x.md')
      draft('m/sub/deep/p.yaml', 'm/x.md')
      draft('m/subway.yaml', 'm/x.md')
      folders = [{ path: 'm/sub', name: 'sub' }]
      await shown()
      await delOn('m/a.yaml', 'm/sub')
      expect(box()!.textContent).toContain('Unsaved changes to A.yaml, p.yaml will be lost.')
      await press('confirm')
      expect([...drafts.entries.values()].map(e => e.path)).toEqual(['m/subway.yaml'])
    })

    it('of more than ten presets: ten and the number of the rest', async () => {
      folders = [{ path: 'm/sub', name: 'sub' }]
      const presets = Array.from({ length: 13 }, (_, i) => `p${String(i + 10)}.yaml`)
      for (const name of presets) draft(`m/sub/${name}`, 'm/x.md')
      await shown()
      await delOn('m/sub')
      expect(box()!.textContent).toContain(`Unsaved changes to ${presets.slice(0, 10).join(', ')}, and 3 more will be lost.`)
    })

    it('are read for the question, not taken from what the list knew', async () => {
      await shown()
      const reads = drafts.callsOf('draft_list').length
      draft('m/a.yaml', 'm/x.md')
      await delOn('m/a.yaml')
      expect(drafts.callsOf('draft_list').length).toBeGreaterThan(reads)
      expect(box()!.textContent).toContain('Unsaved changes to a.yaml will be lost.')
    })

    it('made while the plan is read are named', async () => {
      await shown()
      const release = holdPlan()
      await delOn('m/a.yaml')
      draft('m/a.yaml', 'm/x.md')
      await release()
      expect(box()!.textContent).toContain('Unsaved changes to a.yaml will be lost.')
    })

    it.each([
      ['Delete', {}, 'confirm'],
      ['Delete anyway', { roles: [{ role: 'priming', path: 'm/a.yaml' }] }, 'confirm'],
      ['Move and remove references too', { presets: ['m/p.yaml'] }, 'alternative'],
    ] as [string, Partial<Plan>, string][])('made while the question is open: %s deletes nothing yet, and the question comes again with them', async (_what, plan, button) => {
      plans = { 'm/a.yaml': plan }
      await shown()
      await delOn('m/a.yaml')
      expect(box()!.textContent).not.toContain('Unsaved')
      draft('m/a.yaml', 'm/x.md')
      await press(button)
      expect(sent()).toEqual([])
      expect(drafts.entry('d', 'm/a.yaml')).toBeDefined()
      expect(box()!.textContent).toContain('Unsaved changes to a.yaml will be lost.')
      // Named now, they are asked about no third time.
      await pressOnceHeld(button, () => expect(sent()).toHaveLength(1))
      expect(rows.map(r => r.path)).not.toContain('m/a.yaml')
    })

    it('that cannot be read any more at the answer: the question comes again and says so', async () => {
      await shown()
      await delOn('m/a.yaml')
      drafts.refuseNext('draft_list', 'ipc', 'no answer', 2)
      await press('confirm')
      expect(sent()).toEqual([])
      expect(box()!.textContent).toContain('Unsaved changes could not be checked.')
      drafts.refuseNext('draft_list', 'ipc', 'no answer', 1)
      await pressOnceHeld('confirm', () => expect(sent()).toHaveLength(1))
    })

    it('that cannot be read are said to be unknown', async () => {
      await shown()
      drafts.refuseNext('draft_list', 'ipc', 'no answer')
      await delOn('m/b.md')
      expect(box()!.textContent).toContain('Unsaved changes could not be checked.')
    })

    it('of another preset lose the removed reference, so its next save does not write it back', async () => {
      draft('m/p.yaml', 'm/b.md', 'm/x.md')
      plans = { 'm/b.md': { presets: ['m/p.yaml'] } }
      await shown()
      await delOn('m/b.md')
      expect(box()!.textContent).not.toContain('Unsaved')
      await press('alternative')
      expect(drafts.callsOf('draft_apply_map')).toEqual([{ daemonId: 'd', mapping: [], removed: ['m/b.md'], removedExact: [], written: ['m/p.yaml'], trashed: ['m/b.md'] }])
      expect(JSON.stringify(drafts.entry('d', 'm/p.yaml')!.current)).not.toContain('m/b.md')
      expect(JSON.stringify(drafts.entry('d', 'm/p.yaml')!.current)).toContain('m/x.md')
    })

    it.each([
      ['m/review/SKILL.md', 'SkillFile'],
      ['m/stop/hooks.json', 'HookFile'],
    ] as const)('of another preset lose the lines its file lost with a lone %s, and keep the other files of that folder', async (path, kind) => {
      const { whole, left } = linesAround(path)
      drafts.put('d', 'm/p.yaml', list(...whole, 'm/new.md'), { baseline: list(...whole) })
      rows = [row(path, kind)]
      plans = { [path]: { presets: ['m/p.yaml'] } }
      await shown({ folder: path.slice(0, path.lastIndexOf('/')) })
      await delOn(path)
      await press('alternative')
      const { current, baseline } = drafts.entry('d', 'm/p.yaml')!
      expect(instructionsOf(baseline)).toEqual(left)
      expect(instructionsOf(current)).toEqual([...left, 'm/new.md'])
    })

    it('that did not follow are told', async () => {
      await shown()
      drafts.refuseNext('draft_apply_map', 'invalid-argument', 'map refused')
      await delOn('m/b.md')
      await press('confirm')
      expect(notice()).toBe('Unsaved drafts may still name the deleted items: map refused')
    })
  })

  describe('the paths are fixed at the press', () => {
    it('a click then Del at once: the clicked row, although the shell has not answered the selection yet', async () => {
      const { actions } = await shown({ selection: ['m/a.yaml'] })
      actions.select.mockImplementation(() => new Promise(() => {}))
      await delOn('m/c.md')
      expect(planned()).toEqual([['m/c.md']])
      expect(box()!.textContent).toContain('c.md')
    })

    it('a select that failed: what the list shows as selected', async () => {
      const { actions } = await shown({ selection: ['m/a.yaml'] })
      actions.select.mockRejectedValueOnce(new Error('lost'))
      fireEvent.click(rowOf('m/c.md'))
      await settled()
      body().focus()
      del()
      await settled()
      expect(planned()).toEqual([['m/a.yaml']])
    })

    it('selected rows the list does not show are no part of it; with none shown Del does nothing', async () => {
      const { show } = await shown({ selection: ['m/b.md', 'm/hidden.md', 'other/x.md'] })
      body().focus()
      del()
      await settled()
      expect(planned()).toEqual([['m/b.md']])
      await press('cancel')
      act(() => show({ selection: ['m/hidden.md'] }))
      del()
      await settled()
      expect(planned()).toHaveLength(1)
      expect(box()).toBeNull()
    })

    it.each([
      ["an agent's select", (pane: Awaited<ReturnType<typeof shown>>) => pane.show({ selection: ['m/d.md'], selection_kinds: ['instruction'] })],
      ['a click on another row', () => void fireEvent.click(rowOf('m/d.md'))],
      ['a sort', (pane: Awaited<ReturnType<typeof shown>>) => pane.show({ sort_column: 'name', sort_descending: true })],
      ['a filter that hides them', (pane: Awaited<ReturnType<typeof shown>>) => pane.show({ filter: ['preset'] })],
    ])('while the plan is read, %s changes nothing of it', async (_what, meanwhile) => {
      const pane = await shown()
      const release = holdPlan()
      await delOn('m/b.md', 'm/c.md')
      await act(async () => void meanwhile(pane))
      await release()
      expect([...names().children].map(el => el.textContent)).toEqual(['b.md', 'c.md'])
      await press('confirm')
      expect(sent()).toEqual([{ paths: ['m/b.md', 'm/c.md'], root_generation: 1n }])
    })

    it('while the question is open, an agent selects others and takes the list elsewhere: the named items go, the new selection stays', async () => {
      const { show, actions } = await shown()
      await delOn('m/b.md')
      await act(async () => show({ selection: ['m/d.md'], selection_kinds: ['instruction'], folder: 'm/sub' }))
      const selects = actions.select.mock.calls.length
      await press('confirm')
      expect(sent()).toEqual([{ paths: ['m/b.md'], root_generation: 1n }])
      expect(actions.select).toHaveBeenCalledTimes(selects)
    })

    it('a selection somebody added to meanwhile loses only what went', async () => {
      const { show } = await shown()
      await delOn('m/b.md')
      await act(async () => show({ selection: ['m/b.md', 'm/d.md'], selection_kinds: ['instruction'] }))
      await press('confirm')
      expect(chosen()).toEqual(['m/d.md'])
    })

    it('the generation too: mounts that changed since the press end it with a notice, not a second try', async () => {
      const { show } = await shown()
      await delOn('m/b.md')
      generation = 2n
      act(() => show({}, { ...STATUS_READ, data: { ...STATUS, root_generation: 2n } }))
      await press('confirm')
      expect(sent()).toEqual([{ paths: ['m/b.md'], root_generation: 1n }])
      expect(box()).toBeNull()
      expect(notice()).toBe('Could not delete b.md: the library folders changed since they were read — they are read again, try again')
      expect(chosen()).toEqual(['m/b.md'])
    })

    it('a stale generation at the plan: no question', async () => {
      await shown()
      generation = 2n
      await delOn('m/b.md', 'm/c.md')
      expect(box()).toBeNull()
      expect(notice()).toBe('Could not delete 2 items: the library folders changed since they were read — they are read again, try again')
    })

    it('with no status read yet the delete is refused with that reason', async () => {
      await shown({}, { data: undefined, error: null, isPending: true, isFetching: true })
      await delOn('m/b.md')
      expect(planned()).toEqual([])
      expect(notice()).toBe('Could not delete b.md: The library is not ready yet — try again.')
    })
  })

  describe('one press, one question', () => {
    it('a held Del and a second one while the plan is read ask once', async () => {
      await shown()
      const release = holdPlan()
      await delOn('m/b.md')
      expect(del({ repeat: true })).toBe(false)
      expect(del()).toBe(false)
      fireEvent.click(rowOf('m/c.md'))
      del()
      await release()
      expect(planned()).toEqual([['m/b.md']])
      expect(box()!.querySelector('h2')!.textContent).toBe('Delete “b.md”?')
      await press('cancel')
      expect(box()).toBeNull()
    })

    it("the repeats of the Enter that chose the menu's Delete answer nothing", async () => {
      await shown()
      fireEvent.contextMenu(rowOf('m/b.md'))
      fireEvent.click(menuItem('delete'))
      await waitFor(() => expect(box()).not.toBeNull())
      act(() => screen.getByTestId('library-delete-confirm').focus())
      for (const key of ['Enter', ' ']) fireEvent.keyDown(document.activeElement!, { key, repeat: true })
      fireEvent.keyUp(document.activeElement!, { key: ' ' })
      await settled()
      expect(sent()).toEqual([])
      expect(box()).not.toBeNull()
    })

    it('an Enter ahead of the question opens nothing; after it Enter opens again', async () => {
      await shown()
      const release = holdPlan()
      await delOn('m/b.md')
      shell.invoke.mockClear()
      fireEvent.keyDown(body(), { key: 'Enter' })
      expect(shell.invoke).not.toHaveBeenCalled()
      await release()
      expect(box()!.querySelector('h2')!.textContent).toBe('Delete “b.md”?')
      expect(sent()).toEqual([])
      await press('cancel')
      fireEvent.keyDown(body(), { key: 'Enter' })
      expect(shell.invoke).toHaveBeenCalledWith('os_open_path', { file: { path: 'm/b.md', skill_folder: null } })
    })

    it('one that comes more than a second after the press holds its buttons and has the focus on none', async () => {
      await shown()
      const now = vi.spyOn(performance, 'now')
      const release = holdPlan()
      await delOn('m/b.md')
      const at = performance.now()
      now.mockImplementation(() => at + 1500)
      await release()
      expect(screen.getByTestId('library-delete-cancel')).not.toBe(document.activeElement)
      await press('confirm')
      expect(sent()).toEqual([])
      now.mockRestore()
    })

    it('Del is left alone in the search box and in the name field', async () => {
      await shown()
      fireEvent.click(rowOf('m/b.md'))
      const search = screen.getByRole('searchbox', { name: 'Search' })
      search.focus()
      expect(fireEvent.keyDown(search, { key: 'Delete' })).toBe(true)
      body().focus()
      fireEvent.keyDown(body(), { key: 'F2' })
      expect(fireEvent.keyDown(screen.getByRole('textbox', { name: 'Name' }), { key: 'Delete' })).toBe(true)
      await settled()
      expect(planned()).toEqual([])
    })

    it('the waiting cue shows once the plan takes longer than 0.3 s, and goes with the question', async () => {
      await shown()
      await settled()
      vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
      const release = holdPlan()
      fireEvent.click(rowOf('m/b.md'))
      body().focus()
      del()
      await act(async () => vi.advanceTimersByTime(INDEXING_CUE_DELAY_MS - 1))
      expect(screen.queryByText('Preparing to delete…')).toBeNull()
      await act(async () => vi.advanceTimersByTime(1))
      expect(screen.getByText('Preparing to delete…')).toBeTruthy()
      expect(screen.queryByText('Indexing…')).toBeNull()
      vi.useRealTimers()
      await release()
      await waitFor(() => expect(box()).not.toBeNull())
      expect(screen.queryByText('Preparing to delete…')).toBeNull()
    })
  })

  describe('the person goes on while the plan is read: the question is dropped', () => {
    it.each([
      ['to another folder', (pane: Awaited<ReturnType<typeof shown>>) => pane.show({ folder: 'm/sub' })],
      ['to another tab', (pane: Awaited<ReturnType<typeof shown>>) => pane.showTab(false)],
      ['and closes the slot', (pane: Awaited<ReturnType<typeof shown>>) => pane.unmount()],
      [
        'to another slot',
        () => {
          const other = document.body.appendChild(document.createElement('button'))
          other.dataset.other = ''
          other.focus()
        },
      ],
      ['and names an item', () => void fireEvent.keyDown(body(), { key: 'F2' })],
    ])('%s', async (_what, go) => {
      const pane = await shown()
      const release = holdPlan()
      await delOn('m/b.md')
      // An act of the person's own, whatever it does here.
      fireEvent.keyDown(document.activeElement!, { key: 'ArrowRight' })
      await act(async () => void go(pane))
      await release()
      await settled()
      expect(box()).toBeNull()
      expect(sent()).toEqual([])
      expect(keyFailures()).toEqual([])
      document.querySelector('[data-other]')?.remove()
    })

    it('to another slot, in the same moment as the plan comes', async () => {
      const other = document.body.appendChild(document.createElement('button'))
      let comes = () => {}
      onPlan = args => new Promise(resolve => (comes = () => resolve(foreseen(args.paths))))
      await shown()
      await delOn('m/b.md')
      await act(async () => {
        fireEvent.keyDown(document.activeElement!, { key: 'ArrowRight' })
        other.focus()
        comes()
      })
      await settled()
      await settled()
      expect(box()).toBeNull()
      expect(sent()).toEqual([])
      other.remove()
    })

    it.each([
      ['a press outside the list, then the folder', () => pressOn(document.body), (pane: Awaited<ReturnType<typeof shown>>) => pane.show({ folder: 'm/sub' })],
      ['a double click on a folder, then that folder', () => void fireEvent.doubleClick(rowOf('m/sub')), (pane: Awaited<ReturnType<typeof shown>>) => pane.show({ folder: 'm/sub' })],
      ['a key of the keymap, then the tab', () => void fireEvent.keyDown(body(), { key: 'ArrowLeft', altKey: true }), (pane: Awaited<ReturnType<typeof shown>>) => pane.showTab(false)],
    ])('by an act the shell answers only later: %s', async (_what, does, comes) => {
      folders = [{ path: 'm/sub', name: 'sub' }]
      const pane = await shown()
      const release = holdPlan()
      await delOn('m/b.md')
      await act(async () => does())
      await settled()
      await act(async () => comes(pane))
      await release()
      expect(box()).toBeNull()
      expect(sent()).toEqual([])
      expect(keyFailures()).toEqual([])
    })

    it('and names an item, although that name is answered before the plan', async () => {
      await shown()
      const release = holdPlan()
      await delOn('m/b.md')
      fireEvent.click(rowOf('m/d.md'))
      body().focus()
      fireEvent.keyDown(body(), { key: 'F2' })
      await settled()
      fireEvent.change(screen.getByRole('textbox', { name: 'Name' }), { target: { value: 'e.md' } })
      await act(async () => void fireEvent.keyDown(screen.getByRole('textbox', { name: 'Name' }), { key: 'Enter' }))
      await settled()
      expect(calls('library.rename')).toHaveLength(1)
      expect(screen.queryByRole('textbox', { name: 'Name' })).toBeNull()
      await release()
      expect(box()).toBeNull()
      expect(sent()).toEqual([])
    })
  })

  describe('something else moves the screen while the plan is read: the person asked for it, so the question comes', () => {
    it.each([
      ['another folder', (pane: Awaited<ReturnType<typeof shown>>) => pane.show({ folder: 'm/sub' })],
      ['another tab', (pane: Awaited<ReturnType<typeof shown>>) => pane.showTab(false)],
      [
        'the focus in another slot',
        () => {
          const other = document.body.appendChild(document.createElement('button'))
          other.dataset.other = ''
          other.focus()
        },
      ],
    ].flatMap(([what, go]) => [
      [what, go, false],
      [`${what as string}, after a click of the person on a row and before one in the list`, go, true],
    ] as [string, (pane: Awaited<ReturnType<typeof shown>>) => void, boolean][]))('%s', async (_what, go, clicks) => {
      const pane = await shown()
      const release = holdPlan()
      await delOn('m/b.md')
      if (clicks) pressOn(rowOf('m/c.md'))
      await settled()
      await act(async () => void go(pane))
      if (clicks && !document.querySelector('[data-other]')) pressOn(body())
      await release()
      await waitFor(() => expect(box()).not.toBeNull())
      await press('confirm')
      expect(sent()).toEqual([{ paths: ['m/b.md'], root_generation: 1n }])
      document.querySelector('[data-other]')?.remove()
    })

    it('the slot closed: nothing is deleted, and that is told', async () => {
      const { unmount } = await shown()
      const release = holdPlan()
      await delOn('m/b.md')
      pressOn(rowOf('m/c.md'))
      await settled()
      unmount()
      await release()
      expect(sent()).toEqual([])
      expect(keyFailures().map(({ commandId, message }) => [commandId, message])).toEqual([
        [LIBRARY_COMMANDS.delete, 'm/b.md: the library was closed before it could be confirmed'],
      ])
    })
  })

  describe('over a list that shows another folder, or over another tab, each item is named by its path', () => {
    const elsewhere: [string, (pane: Awaited<ReturnType<typeof shown>>) => void][] = [
      ['another folder', pane => pane.show({ folder: 'm/sub' })],
      ['another tab', pane => pane.showTab(false)],
    ]
    it.each(elsewhere)('%s: the question, the one that comes again, and what stayed', async (_what, go) => {
      const pane = await shown()
      const release = holdPlan()
      await delOn('m/b.md', 'm/c.md')
      await act(async () => go(pane))
      await release()
      await waitFor(() => expect(box()).not.toBeNull())
      expect([...names().children].map(el => el.textContent)).toEqual(['m/b.md', 'm/c.md'])
      plans = { 'm/c.md': { presets: ['m/p.yaml'] } }
      await press('confirm')
      expect([...names().children].map(el => el.firstChild!.textContent)).toEqual(['m/b.md', 'm/c.md'])
      fails = { 'm/c.md': { code: 'not-found', args: {} } }
      await pressOnceHeld('confirm', () => expect(sent()).toHaveLength(2))
      expect(notice() ?? keyFailures().map(f => f.message).join()).toMatch(/m\/c\.md: it is no longer there$/)
    })

    it('a list that went elsewhere while the first question was open: the second one', async () => {
      const { show } = await shown()
      await delOn('m/b.md')
      expect(screen.queryByTestId('library-delete-names')).toBeNull()
      plans = { 'm/b.md': { presets: ['m/p.yaml'] } }
      act(() => show({ folder: 'm/sub' }))
      await press('confirm')
      expect(names().textContent).toBe('m/b.md')
    })
  })

  describe('what is open while the plan is read comes first', () => {
    it('a menu opened meanwhile is not closed by it: the question waits until it is gone', async () => {
      await shown()
      const release = holdPlan()
      await delOn('m/b.md')
      fireEvent.contextMenu(rowOf('m/c.md'))
      await release()
      expect(box()).toBeNull()
      expect(menuItem('delete')).not.toBeNull()
      pressOn(document.body)
      await waitFor(() => expect(box()).not.toBeNull())
      expect(box()!.querySelector('h2')!.textContent).toBe('Delete “b.md”?')
    })

    it('another dialog open then comes first', async () => {
      await shown()
      const release = holdPlan()
      await delOn('m/b.md')
      const other = render(
        <Modal testId="other-overlay" labelledBy="x" onBack={() => {}}>
          <button>other</button>
        </Modal>,
      )
      await release()
      expect(box()).toBeNull()
      other.unmount()
      body().focus()
      await waitFor(() => expect(box()).not.toBeNull())
    })
  })

  describe('a name typed in the list is dealt with before it', () => {
    const field = () => screen.queryByRole('textbox', { name: 'Name' }) as HTMLInputElement | null
    const renames = () => calls('library.rename').map(({ path, name }) => [path, name])
    async function naming(path: string, typed: string) {
      fireEvent.click(rowOf(path))
      body().focus()
      fireEvent.keyDown(body(), { key: 'F2' })
      await settled()
      fireEvent.change(field()!, { target: { value: typed } })
    }

    it('half typed with the focus taken from it: Del gives it the focus back and deletes nothing', async () => {
      await shown()
      await naming('m/b.md', 'half.md')
      act(() => body().focus())
      await settled()
      expect(field()!.value).toBe('half.md')
      del()
      await settled()
      expect(document.activeElement).toBe(field())
      expect(field()!.value).toBe('half.md')
      expect(planned()).toEqual([])
      expect(renames()).toEqual([])
    })

    it("left by the press on another row's menu: it is sent and answered first, then that row is asked about", async () => {
      await shown()
      await naming('m/b.md', 'new.md')
      const more = rowOf('m/d.md').querySelector<HTMLElement>('[aria-haspopup="menu"]')!
      pressOn(more)
      await settled()
      expect(renames()).toEqual([])
      pressOn(menuItem('delete'))
      await waitFor(() => expect(box()).not.toBeNull())
      expect(box()!.querySelector('h2')!.textContent).toBe('Delete “d.md”?')
      const order = daemon.busCommand.mock.calls.map(([name]) => name).filter(name => name === 'library.rename' || name === 'library.deletePlan')
      expect(order).toEqual(['library.rename', 'library.deletePlan'])
      expect(renames()).toEqual([['m/b.md', 'new.md']])
    })

    it('an unanswered rename of the chosen row itself: once it is done, nothing is at the chosen path, and what stands there by then stays', async () => {
      await shown()
      await naming('m/b.md', 'new.md')
      let settle = () => {}
      const bus = daemon.busCommand.getMockImplementation()!
      daemon.busCommand.mockImplementation(async (name, args) => {
        if (name !== 'library.rename') return bus(name, args)
        await new Promise<void>(resolve => (settle = resolve))
        return renamedAs(args)
      })
      await act(async () => void fireEvent.keyDown(field()!, { key: 'Enter' }))
      del()
      await settled()
      expect(planned()).toEqual([])
      await act(async () => settle())
      await settled()
      expect(planned()).toEqual([])
      expect(sent()).toEqual([])
      expect(box()).toBeNull()
      expect(notice()).toBe('Could not delete b.md: it is no longer there')
    })
  })

  describe('the menu', () => {
    const openOn = (path: string) => fireEvent.contextMenu(rowOf(path))
    const choose = async () => {
      fireEvent.click(menuItem('delete'))
      await settled()
    }

    it('has Delete in red under Rename, with its key, before Refresh', async () => {
      await shown()
      openOn('m/b.md')
      const ids = [...document.querySelectorAll('[data-library-list-menu-item]')].map(el => el.getAttribute('data-library-list-menu-item'))
      expect(ids.slice(-3)).toEqual(['rename', 'delete', 'refresh'])
      expect(menuItem('delete').hasAttribute('data-danger')).toBe(true)
      expect(menuItem('delete').textContent).toBe('DeleteDelete')
    })

    it('on a row outside the selection: that row alone', async () => {
      await shown({ selection: ['m/a.yaml', 'm/d.md'] })
      openOn('m/b.md')
      await choose()
      expect(planned()).toEqual([['m/b.md']])
    })

    it('on a row of the selection: the selected rows the list shows', async () => {
      await shown({ selection: ['m/d.md', 'm/hidden.md', 'm/b.md'] })
      openOn('m/b.md')
      await choose()
      expect(planned()).toEqual([['m/b.md', 'm/d.md']])
    })

    it('what it is about is what was selected as it opened, whatever an agent selects while it is open', async () => {
      const { show } = await shown({ selection: ['m/b.md', 'm/d.md'] })
      openOn('m/b.md')
      act(() => show({ selection: ['m/a.yaml'], selection_kinds: ['preset'] }))
      await choose()
      expect(planned()).toEqual([['m/b.md', 'm/d.md']])
    })

    it("a finger's long press opens it, and the question follows", async () => {
      mainPointer('finger')
      await shown()
      longPress(rowOf('m/b.md'))
      await waitFor(() => expect(menuItem('delete')).not.toBeNull())
      await choose()
      expect(box()!.querySelector('h2')!.textContent).toBe('Delete “b.md”?')
    })

    it('opened by a long press with the focus in another slot: the question comes, and after it the list has the focus', async () => {
      mainPointer('finger')
      const other = document.body.appendChild(document.createElement('button'))
      try {
        await shown()
        other.focus()
        longPress(rowOf('m/b.md'))
        await waitFor(() => expect(menuItem('delete')).not.toBeNull())
        // The tap on the item is one act of the person's; what gives the focus back is not.
        fireEvent.pointerDown(menuItem('delete'), { pointerType: 'touch' })
        fireEvent.pointerUp(menuItem('delete'), { pointerType: 'touch' })
        await choose()
        expect(box()!.querySelector('h2')!.textContent).toBe('Delete “b.md”?')
        await press('cancel')
        expect(document.activeElement).toBe(body())
      } finally {
        other.remove()
      }
    })

    it.each([
      ['a mount', null, 'team', 'Remove this folder in the folder tree'],
      ['the built-in mount', null, 'built-in', 'The built-in folder cannot be deleted'],
      ['a folder behind a link', 'm', 'm/link', 'the path goes through a link inside the library'],
    ])('on %s it is dimmed with the reason, and Del does nothing', async (_what, folder, path, reason) => {
      rows = folder === null ? [] : [row('m/link', null, { state: { code: 'path-through-link', args: {} } })]
      folders = folder === null ? [{ path: 'team', name: 'team', state: 'ok' }, { path: 'built-in', name: 'built-in', state: 'ok' }] : []
      await shown({ folder })
      openOn(path)
      expect(menuItem('delete').getAttribute('aria-disabled')).toBe('true')
      expect(menuItem('delete').title).toContain(reason)
      fireEvent.keyDown(document.activeElement!, { key: 'Escape' })
      await delOn(path)
      expect(planned()).toEqual([])
      expect(box()).toBeNull()
      expect(notice()).toBeNull()
    })
  })

  describe('what stays', () => {
    const LOCKED = { code: 'library-write-failed', args: { why: 'It is being used by another process.' } }

    it('a file that cannot go at the act is named with why and stays selected; the others are gone', async () => {
      await shown()
      await delOn('m/b.md', 'm/c.md')
      fails = { 'm/c.md': LOCKED }
      await press('confirm')
      expect(notice()).toBe('Could not delete c.md: It is being used by another process.')
      await waitFor(() => expect(rowPaths()).toEqual(['m/a.yaml', 'm/c.md', 'm/d.md']))
      expect(chosen()).toEqual(['m/c.md'])
      expect(focusedRow()).toBe('m/c.md')
    })

    it('named as the question named it: one of two rows of one name with its path, a skill with both its names', async () => {
      rows = [row('m/b.md', 'Instruction'), row('m/x/b.md', 'Instruction'), row('m/review-old', 'Skill', { name: 'review' })]
      await shown()
      fireEvent.change(screen.getByRole('searchbox', { name: 'Search' }), { target: { value: 'b' } })
      await waitFor(() => expect(screen.getByRole('columnheader', { name: 'Location' })).toBeTruthy())
      await delOn('m/b.md', 'm/x/b.md', 'm/review-old')
      fails = { 'm/b.md': LOCKED, 'm/review-old': LOCKED }
      await press('confirm')
      expect(notice()!.split('\n').sort()).toEqual([
        'Could not delete m/b.md: It is being used by another process.',
        'Could not delete review (review-old): It is being used by another process.',
      ])
    })

    it('one the plan already knows leaves the call: the question does not name it, nor who refers to it, and it is not deleted should it be back', async () => {
      fails = { 'm/b.md': { code: 'not-found', args: {} } }
      plans = { 'm/b.md': { presets: ['m/p.yaml'] } }
      await shown()
      await delOn('m/b.md', 'm/c.md', 'm/d.md')
      expect(planned()).toEqual([
        ['m/b.md', 'm/c.md', 'm/d.md'],
        ['m/c.md', 'm/d.md'],
      ])
      expect(box()!.querySelector('h2')!.textContent).toBe('Delete 2 items?')
      expect(buttons()).toEqual(['Cancel', 'Delete'])
      fails = {}
      await press('confirm')
      expect(sent()).toEqual([{ paths: ['m/c.md', 'm/d.md'], root_generation: 1n }])
      expect(notice()).toBe('Could not delete b.md: it is no longer there')
    })

    it.each([
      [{ code: 'library-unavailable', args: { mount: 'm' } }, 'its library folder cannot be read'],
      [{ code: 'trash-unusable', args: { mount: 'm' } }, 'its .trash folder cannot be used'],
      [{ code: 'a-code-of-tomorrow', args: {} }, 'an unexpected error occurred'],
    ])('nothing that can go: no question, the reason of each (%j)', async (why, words) => {
      fails = { 'm/b.md': why }
      await shown()
      await delOn('m/b.md')
      expect(box()).toBeNull()
      expect(sent()).toEqual([])
      expect(notice()).toBe(`Could not delete b.md: ${words}`)
    })

    it('no answer to the delete: it may still finish, and the list is read anew', async () => {
      onDelete = async () => {
        throw new OutcomeUnknownError('lost')
      }
      await shown()
      await delOn('m/b.md')
      const reads = listCalls().length
      await press('confirm')
      expect(notice()).toBe('Delete may still finish — check the list.')
      await waitFor(() => expect(listCalls().length).toBeGreaterThan(reads))
    })

    it('no answer to the plan: nothing was deleted', async () => {
      onPlan = async () => {
        throw new OutcomeUnknownError('lost')
      }
      await shown()
      await delOn('m/b.md')
      expect(notice()).toBe('Could not delete b.md: Engram did not answer in time')
    })
  })

  describe('an outcome with the pane off the screen is told on a band of the window', () => {
    let settle: (answer: () => unknown) => void
    const off: [string, (pane: Awaited<ReturnType<typeof shown>>) => void][] = [
      ['its tab hidden', pane => pane.showTab(false)],
      ['the slot closed', pane => pane.unmount()],
    ]
    async function confirmedThen(go: (pane: Awaited<ReturnType<typeof shown>>) => void) {
      onDelete = args =>
        new Promise((resolve, reject) => {
          settle = answer => {
            try {
              resolve(answer() ?? remove(args))
            } catch (e) {
              reject(e)
            }
          }
        })
      const pane = await shown()
      await delOn('m/b.md')
      await press('confirm')
      await act(async () => go(pane))
    }
    const told = () => keyFailures().map(({ commandId, message, done }) => [commandId, message, done])

    it.each(off)('%s: what stayed, with why', async (_what, go) => {
      await confirmedThen(go)
      fails = { 'm/b.md': { code: 'not-found', args: {} } }
      await act(async () => settle(() => undefined))
      await settled()
      expect(told()).toEqual([[LIBRARY_COMMANDS.delete, 'm/b.md: it is no longer there', undefined]])
    })

    it.each(off)('%s: a refusal, no answer, and what did not follow', async (_what, go) => {
      await confirmedThen(go)
      await act(async () =>
        settle(() => {
          throw refused('root-generation-stale')
        }),
      )
      await settled()
      expect(told()).toEqual([
        [LIBRARY_COMMANDS.delete, 'm/b.md: the library folders changed since they were read — they are read again, try again', undefined],
      ])
    })

    it.each(off)('%s: no answer', async (_what, go) => {
      await confirmedThen(go)
      await act(async () =>
        settle(() => {
          throw new OutcomeUnknownError('lost')
        }),
      )
      await settled()
      expect(told()).toEqual([[LIBRARY_COMMANDS.delete, null, undefined]])
    })

    it.each(off)('%s: what did not follow, not as a failure', async (_what, go) => {
      await confirmedThen(go)
      drafts.refuseNext('draft_apply_map', 'invalid-argument', 'map refused')
      await act(async () => settle(() => undefined))
      await settled()
      expect(told()).toEqual([[LIBRARY_COMMANDS.delete, 'Unsaved drafts may still name the deleted items: map refused', 'm/b.md']])
    })

    it('a referrer that came meanwhile: asked over the shown tab; with the slot closed nothing is deleted and that is told', async () => {
      await confirmedThen(pane => pane.unmount())
      plans = { 'm/b.md': { presets: ['m/p.yaml'] } }
      await act(async () => settle(() => undefined))
      await settled()
      expect(box()).toBeNull()
      expect(rows).toHaveLength(4)
      expect(told()).toEqual([[LIBRARY_COMMANDS.delete, 'm/b.md: the library was closed before it could be confirmed', undefined]])
    })

    it('the slot closed while the question is open: nothing is deleted', async () => {
      const { unmount } = await shown()
      await delOn('m/b.md')
      unmount()
      await settled()
      expect(box()).toBeNull()
      expect(sent()).toEqual([])
    })
  })
})

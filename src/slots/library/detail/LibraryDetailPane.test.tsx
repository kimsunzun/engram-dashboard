import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const daemon = vi.hoisted(() => ({
  busCommand: vi.fn(async (_name: string, _args: unknown): Promise<unknown> => ({})),
}))
vi.mock('../../../api/clientFactory', () => ({
  agentClient: { busCommand: (name: string, args: unknown) => daemon.busCommand(name, args) },
}))
const os = vi.hoisted(() => ({ openPath: vi.fn(async (_file: unknown): Promise<unknown> => ({ outcome: 'opened' })) }))
vi.mock('../../../api/localOs', () => ({ openPath: (file: unknown) => os.openPath(file) }))
const shell = vi.hoisted(() => ({ focusLast: vi.fn(async (_agentId: string): Promise<boolean> => true) }))
vi.mock('../../../api/libraryScreenCommand', () => ({ focusLast: (agentId: string) => shell.focusLast(agentId) }))
const graph = vi.hoisted(() => ({ show: vi.fn(async (_target: unknown): Promise<void> => {}) }))
vi.mock('../../../commands/referenceGraphCommands', async importOriginal => ({
  ...(await importOriginal<typeof import('../../../commands/referenceGraphCommands')>()),
  showInReferenceGraph: (target: unknown) => graph.show(target),
}))

import { BusCommandError } from '../../../api/agentClient'
import { __resetRegistryForTest, CommandFailure, register } from '../../../commands/registry'
import type { FileTextRow, LibraryReadOk, LibraryStatusOk } from '../../../api/busTypes'
import type { ViewStates } from '../../../../src-tauri/bindings/ViewStates'
import type { LibraryActions } from '../libraryActions'
import { classSpecificity, selectionFills } from '../../../styles/testing/selectionFills'
import { clearLibraryQueriesForTest, invalidateLibrary, LibraryQueryProvider, type LibraryQuery } from '../libraryQueries'
import { refreshLibraryViewStates, resetLibraryViewStoreForTest, type LibraryViewState } from '../libraryViewStore'
import fileLinesCss from './fileLines.css?raw'
import LibraryDetailPane, { ItemDetail } from './LibraryDetailPane'
import detailPaneSource from './LibraryDetailPane.tsx?raw'
import { KEEP_OLD_MS, READ_SETTLE_MS } from './useDetailRead'
import { mainPointer, tap } from '../../../device/testing/finger'


function text(body: string, over: Partial<FileTextRow> = {}): FileTextRow {
  return { size: body.length, text: body, truncated: false, checked_to_cap: false, problem: null, problem_past_cut: false, ...over }
}

function readOk(path: string, over: Partial<LibraryReadOk> = {}, row: Partial<LibraryReadOk['row']> = {}): LibraryReadOk {
  return {
    row: { path, kind: 'Instruction', name: path.split('/').pop() ?? path, references: 0, description: '', ...row },
    absolute: `C:/lib/${path}`,
    presets_direct: [],
    presets_indirect: [],
    agents_direct: [],
    agents_indirect: [],
    new_agent_preset: false,
    excerpt: null,
    settings_fields: [],
    text: text(`# Heading of ${path}`),
    open: { mount: 'team', mount_root: 'C:/lib/team', rel: path, target: 'target' },
    ...over,
  }
}

function view(selection: string[], selection_kinds: string[] = [], folder: string | null = 'team'): LibraryViewState {
  return {
    folder,
    selection,
    selection_kinds,
    expanded: [],
    show_builtin: true,
    widths: [],
    sort_column: null,
    sort_descending: false,
    filter: [],
    locked: null,
  }
}

function statusOf(mounts: LibraryStatusOk['mounts'] = []): LibraryQuery<LibraryStatusOk> {
  return {
    data: { daemon_id: 'd', mounts, config: 'ok', suggested_new: '', root_generation: 1n },
    error: null,
    isPending: false,
    isFetching: false,
  }
}

function fakeActions(): LibraryActions {
  return {
    navigate: vi.fn(async () => {}),
    back: vi.fn(async () => true),
    forward: vi.fn(async () => true),
    select: vi.fn(async () => {}),
    setLayout: vi.fn(async () => {}),
    reveal: vi.fn(async () => {}),
    setCollapse: vi.fn(async () => {}),
  }
}

function renderPane(v: LibraryViewState, status = statusOf()) {
  const actions = fakeActions()
  const tree = (next: LibraryViewState) => (
    <LibraryQueryProvider>
      <LibraryDetailPane number={1} view={next} status={status} actions={actions} />
    </LibraryQueryProvider>
  )
  const utils = render(tree(v))
  return { actions, container: utils.container, show: (next: LibraryViewState) => utils.rerender(tree(next)) }
}

/**
 * Runs the virtual clock by `ms`, then lets the work those timers started settle at that same instant — a fetch's answer and
 * the query cache's notification, which it schedules on a zero-delay timer.
 */
async function advance(ms: number) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms)
  })
  // Each round lets React commit what the last one set off (an effect starting a fetch, an answer notifying).
  for (let i = 0; i < 4; i++) {
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0)
    })
  }
}

const calls = (name: string) => daemon.busCommand.mock.calls.filter(([n]) => n === name).map(([, args]) => args)

/** Answers `library.read` from `answers` by path; a missing path stays pending. */
function readsFrom(answers: Record<string, LibraryReadOk | Error>) {
  daemon.busCommand.mockImplementation(async (name, args) => {
    if (name !== 'library.read') return {}
    const answer = answers[(args as { path: string }).path]
    if (answer === undefined) return new Promise(() => {})
    if (answer instanceof Error) throw answer
    return answer
  })
}

async function openToggles(ids: string[]) {
  const states: ViewStates = {
    revision: 1,
    libraries: [],
    library_collapse: Object.fromEntries(ids.map(id => [id, true])),
    agent_presets: { working_folder: false, presets: false },
    selection: { revision: 1, libraries: [] },
  }
  const logged = vi.spyOn(console, 'error')
  await act(async () => {
    await refreshLibraryViewStates({ listen: async () => () => {}, invoke: async <T,>() => states as T })
  })
  // The refresh applied the whole read — a failed one would log and keep its error.
  expect(logged).not.toHaveBeenCalled()
  logged.mockRestore()
}

beforeEach(() => {
  vi.useFakeTimers()
  resetLibraryViewStoreForTest()
  daemon.busCommand.mockReset()
  daemon.busCommand.mockImplementation(async () => ({}))
  os.openPath.mockReset()
  os.openPath.mockImplementation(async () => ({ outcome: 'opened' }))
  shell.focusLast.mockReset()
  shell.focusLast.mockImplementation(async () => true)
  graph.show.mockReset()
  graph.show.mockImplementation(async () => {})
})

afterEach(() => {
  cleanup()
  clearLibraryQueriesForTest()
  vi.useRealTimers()
})

describe('LibraryDetailPane — what is selected (PRD R15)', () => {
  it('nothing selected = the dimmed guidance line, and nothing is read', async () => {
    const { container } = render(
      <LibraryQueryProvider>
        <LibraryDetailPane number={1} view={view([])} status={statusOf()} actions={fakeActions()} />
      </LibraryQueryProvider>,
    )
    await advance(READ_SETTLE_MS * 2)
    expect(container.textContent).toBe('Select an item to see details.')
    expect(daemon.busCommand).not.toHaveBeenCalled()
  })

  it('a folder shows its name and location only — a folder is no item, so nothing is read', async () => {
    renderPane(view(['team/docs/guides'], ['folder']))
    await advance(READ_SETTLE_MS * 2)
    expect(screen.getByRole('heading').textContent).toBe('guides')
    expect(screen.getByLabelText('Location').textContent).toBe('team › docs')
    expect(calls('library.read')).toEqual([])
  })

  it("a mount's location is its folder on disk, with the mount's warning, label and reason", async () => {
    renderPane(
      view(['team'], ['folder'], null),
      statusOf([{ name: 'team', path: 'D:/team-rules', default: false, builtin: false, writable: true, state: 'missing', state_why: 'D:/team-rules is gone' }]),
    )
    const location = screen.getByLabelText('Location')
    expect(location.textContent).toBe('D:/team-rules⚠ (missing)')
    expect(screen.getByText('⚠ (missing)').getAttribute('title')).toBe('D:/team-rules is gone')
  })

  it('several = "N items selected" with the counts of a one-kind selection, without reading the folder', async () => {
    renderPane(view(['team/a.yaml', 'team/b.yaml', 'team/c.yaml'], ['preset']))
    await advance(READ_SETTLE_MS)
    expect(screen.getByRole('heading').textContent).toBe('3 items selected')
    expect(screen.getByRole('listitem').textContent).toBe('Presets 3')
    expect(daemon.busCommand).not.toHaveBeenCalled()
  })

  it("a mixed selection is counted from the folder's listing", async () => {
    daemon.busCommand.mockImplementation(async name =>
      name === 'library.list'
        ? {
            folder: 'team',
            folders: [{ path: 'team/docs', name: 'docs' }],
            rows: [{ path: 'team/a.md', kind: 'Instruction', name: 'a.md', references: 0, description: '' }],
            unavailable: [],
          }
        : {},
    )
    renderPane(view(['team/a.md', 'team/docs'], ['instruction', 'folder']))
    await advance(0)
    expect(calls('library.list')).toEqual([{ folder: 'team', query: null, kinds: null }])
    expect(screen.getAllByRole('listitem').map(li => li.textContent)).toEqual(['Folders 1', 'Instructions 1'])
  })
})

describe('LibraryDetailPane — the focus when it shows another path (a rename, ADR-0569)', () => {
  async function graphFocused() {
    readsFrom({ 'team/a.md': readOk('team/a.md'), 'team/b.md': readOk('team/b.md') })
    const tree = (path: string) => (
      <LibraryQueryProvider>
        <div data-library-slot="1">
          <div data-library-list-body="" data-testid="list" tabIndex={0} />
          <input data-testid="search" />
          <LibraryDetailPane number={1} view={view([path], ['instruction'])} status={statusOf()} actions={fakeActions()} />
        </div>
      </LibraryQueryProvider>
    )
    const { rerender } = render(tree('team/a.md'))
    await advance(READ_SETTLE_MS)
    const graph = screen.getByRole('button', { name: 'Graph' })
    act(() => graph.focus())
    return {
      graph,
      renamed: async () => {
        rerender(tree('team/b.md'))
        await advance(READ_SETTLE_MS)
        expect(graph.isConnected).toBe(false)
      },
    }
  }

  it('that was on its button goes to the list with that button', async () => {
    const { renamed } = await graphFocused()
    await renamed()
    expect(document.activeElement).toBe(screen.getByTestId('list'))
  })

  it('that has gone elsewhere meanwhile stays there', async () => {
    const { renamed } = await graphFocused()
    act(() => screen.getByTestId('search').focus())
    await renamed()
    expect(document.activeElement).toBe(screen.getByTestId('search'))
  })
})

describe('LibraryDetailPane — counts it cannot know', () => {
  it('a mixed selection holding a path outside the folder listing (a search hit) shows only the total', async () => {
    daemon.busCommand.mockImplementation(async name =>
      name === 'library.list'
        ? {
            folder: 'team',
            folders: [],
            rows: [{ path: 'team/a.md', kind: 'Instruction', name: 'a.md', references: 0, description: '' }],
            unavailable: [],
          }
        : {},
    )
    renderPane(view(['team/a.md', 'team/deep/p.yaml'], ['instruction', 'preset']))
    await advance(0)
    expect(calls('library.list')).toHaveLength(1)
    expect(screen.getByRole('heading').textContent).toBe('2 items selected')
    expect(screen.queryAllByRole('listitem')).toEqual([])
  })
})

describe('LibraryDetailPane — the read guards (PRD SD16)', () => {
  it('reads the selected item only once the selection stayed put for 200 ms, then draws header, location and body', async () => {
    readsFrom({ 'team/docs/intro.md': readOk('team/docs/intro.md', { text: text('---\nname: intro\n---\n# Welcome\n') }) })
    renderPane(view(['team/docs/intro.md'], ['instruction']))
    await advance(READ_SETTLE_MS - 1)
    expect(calls('library.read')).toEqual([])
    await advance(1)
    expect(calls('library.read')).toEqual([{ path: 'team/docs/intro.md', text: true }])
    expect(screen.getByRole('heading', { level: 2 }).textContent).toBe('intro.md')
    expect(screen.getByLabelText('Location').textContent).toBe('team › docs')
    expect(screen.getByLabelText('Front matter').textContent).toBe('name: intro\n')
    expect(screen.getByRole('heading', { level: 1 }).textContent).toBe('Welcome')
  })

  it('stepping across rows reads only the row the selection stops on', async () => {
    readsFrom({})
    const { show } = renderPane(view(['team/a.md'], ['instruction']))
    await advance(READ_SETTLE_MS - 50)
    show(view(['team/b.md'], ['instruction']))
    await advance(READ_SETTLE_MS - 50)
    show(view(['team/c.md'], ['instruction']))
    await advance(READ_SETTLE_MS)
    expect(calls('library.read')).toEqual([{ path: 'team/c.md', text: true }])
  })

  it('an answer for an item no longer selected is never drawn', async () => {
    let answerA: (ok: LibraryReadOk) => void = () => {}
    daemon.busCommand.mockImplementation(async (name, args) => {
      const path = (args as { path: string }).path
      if (name === 'library.read' && path === 'team/a.md') return new Promise(resolve => (answerA = resolve))
      if (name === 'library.read' && path === 'team/b.md') return readOk('team/b.md')
      return {}
    })
    const { show } = renderPane(view(['team/a.md'], ['instruction']))
    await advance(READ_SETTLE_MS)
    show(view(['team/b.md'], ['instruction']))
    await advance(10)
    answerA(readOk('team/a.md'))
    await advance(KEEP_OLD_MS)
    expect(screen.queryByText('Heading of team/a.md')).toBeNull()
    expect(screen.getByRole('heading', { level: 2 }).textContent).toBe('b.md')
    await advance(READ_SETTLE_MS)
    expect(screen.getByText('Heading of team/b.md')).toBeTruthy()
    expect(screen.queryByText('Heading of team/a.md')).toBeNull()
  })

  it('keeps the old body 100 ms after the selection moves, then clears it until the new one answers', async () => {
    readsFrom({ 'team/a.md': readOk('team/a.md') })
    const { show } = renderPane(view(['team/a.md'], ['instruction']))
    await advance(READ_SETTLE_MS)
    expect(screen.getByText('Heading of team/a.md')).toBeTruthy()
    show(view(['team/b.md'], ['instruction']))
    await advance(KEEP_OLD_MS - 1)
    expect(screen.getByText('Heading of team/a.md')).toBeTruthy()
    await advance(1)
    expect(screen.queryByText('Heading of team/a.md')).toBeNull()
    expect(screen.getByRole('heading', { level: 2 }).textContent).toBe('b.md')
  })

  it('a refused read is worded under the header', async () => {
    readsFrom({
      'team/A~1.md': new BusCommandError({ code: 'INVALID_ARGUMENT', message: 'm', args: { code: 'path-alias', args: {} } }),
    })
    renderPane(view(['team/A~1.md'], ['instruction']))
    await advance(READ_SETTLE_MS)
    expect(screen.getByRole('alert').textContent).toBe(
      'This item could not be read: its name on disk differs from the one asked for (a short name)',
    )
  })
})

describe('LibraryDetailPane — the toggles (PRD R15)', () => {
  it('counts presets and agents, direct then indirect; a press writes the shared open set', async () => {
    readsFrom({
      'team/a.md': readOk('team/a.md', {
        presets_direct: ['team/base.yaml'],
        presets_indirect: ['team/outer.yaml'],
        agents_direct: [{ id: '1', name: 'reviewer' }],
      }),
    })
    const { actions } = renderPane(view(['team/a.md'], ['instruction']))
    await advance(READ_SETTLE_MS)
    const presets = screen.getByRole('button', { name: 'Presets 2' })
    expect(presets.getAttribute('aria-expanded')).toBe('false')
    expect(screen.getByRole('button', { name: 'Agents 1' })).toBeTruthy()
    expect(screen.queryByRole('button', { name: /Files/ })).toBeNull()
    fireEvent.click(presets)
    expect(actions.setCollapse).toHaveBeenCalledWith('detail.presets', true)
  })

  // PRD R15 (the user asked for few lines): the top is the name, the location and one row of toggles, nothing else.
  it('the top is header, one cut line of location with the whole place in its tooltip, one row of toggles; the description is in the body', async () => {
    readsFrom({ 'team/deep/p.yaml': readOk('team/deep/p.yaml', { absolute: 'C:/lib/team/deep/p.yaml' }, { kind: 'Preset', description: 'Team preset' }) })
    const { container } = renderPane(view(['team/deep/p.yaml'], ['preset']))
    expect(screen.getByLabelText('Location').title).toBe('team › deep')
    await advance(READ_SETTLE_MS)
    const location = screen.getByLabelText('Location')
    expect(location.title).toBe('C:/lib/team/deep/p.yaml')
    expect(location.querySelector('.truncate')!.textContent).toBe('team › deep')
    const toggles = screen.getAllByRole('button', { expanded: false })
    expect(toggles.map(b => b.textContent)).toEqual(['Presets 0', 'Agents 0'])
    const pane = container.firstElementChild!
    const body = pane.querySelector('[data-detail-body]')!
    // ADR-0602: the text fills the pane, so its bar hides.
    expect(body.classList.contains('engram-scrollbar-hides')).toBe(true)
    expect([...pane.children].map(child => (child.contains(toggles[0]) && child.contains(toggles[1]) ? 'toggles' : child === location ? 'location' : child === body ? 'body' : child.textContent))).toEqual([
      'p.yamlGraph',
      'location',
      'toggles',
      'body',
    ])
    expect(body.contains(screen.getByText('Team preset'))).toBe(true)
  })

  it('a toggle with nothing in it stays, unavailable, and a press opens nothing', async () => {
    readsFrom({ 'team/a.md': readOk('team/a.md') })
    const { actions } = renderPane(view(['team/a.md'], ['instruction']))
    await advance(READ_SETTLE_MS)
    const presets = screen.getByRole('button', { name: 'Presets 0' })
    expect(presets.getAttribute('aria-disabled')).toBe('true')
    fireEvent.click(presets)
    expect(actions.setCollapse).not.toHaveBeenCalled()
  })

  it('an open toggle lists one name per line below the row, indirect ones marked, capped at 7 rows', async () => {
    const indirect = Array.from({ length: 8 }, (_, i) => `team/p${i}.yaml`)
    readsFrom({ 'team/a.md': readOk('team/a.md', { presets_direct: ['team/base.yaml'], presets_indirect: indirect }) })
    renderPane(view(['team/a.md'], ['instruction']))
    await openToggles(['detail.presets'])
    await advance(READ_SETTLE_MS)
    expect(screen.getByRole('button', { name: 'Presets 9' }).getAttribute('aria-expanded')).toBe('true')
    const list = screen.getByLabelText('Presets 9')
    const lines = Array.from(list.querySelectorAll('li')).map(li => li.textContent)
    expect(lines[0]).toBe('team/base.yaml')
    expect(lines[1]).toBe('team/p0.yaml (indirect)')
    expect(lines).toHaveLength(9)
    expect(list.style.maxHeight).toBe('140px')
    expect(list.style.overflowY === 'auto' || list.className.includes('overflow-y-auto')).toBe(true)
  })
})

describe('LibraryDetailPane — the reference links (PRD R15 · SD17)', () => {
  it('a preset name, direct or indirect, goes to that preset in this number (libraryView.reveal)', async () => {
    readsFrom({ 'team/a.md': readOk('team/a.md', { presets_direct: ['team/base.yaml'], presets_indirect: ['team/outer.yaml'] }) })
    const { actions } = renderPane(view(['team/a.md'], ['instruction']))
    await openToggles(['detail.presets'])
    await advance(READ_SETTLE_MS)
    fireEvent.click(screen.getByRole('button', { name: 'team/base.yaml' }))
    fireEvent.click(screen.getByRole('button', { name: 'team/outer.yaml (indirect)' }))
    expect(actions.reveal).toHaveBeenNthCalledWith(1, 'team/base.yaml')
    expect(actions.reveal).toHaveBeenNthCalledWith(2, 'team/outer.yaml')
  })

  it("an agent name shows that agent's open preset slot by its id (slot.focusLast); none open changes nothing here", async () => {
    readsFrom({
      'team/a.md': readOk('team/a.md', {
        agents_direct: [{ id: 'id-7', name: 'reviewer' }],
        agents_indirect: [{ id: 'id-9', name: 'writer' }],
      }),
    })
    shell.focusLast.mockImplementation(async () => false)
    const { actions } = renderPane(view(['team/a.md'], ['instruction']))
    await openToggles(['detail.agents'])
    await advance(READ_SETTLE_MS)
    fireEvent.click(screen.getByRole('button', { name: 'reviewer' }))
    fireEvent.click(screen.getByRole('button', { name: 'writer (indirect)' }))
    await advance(0)
    expect(shell.focusLast.mock.calls).toEqual([['id-7'], ['id-9']])
    expect(actions.reveal).not.toHaveBeenCalled()
    expect(actions.select).not.toHaveBeenCalled()
    expect(actions.navigate).not.toHaveBeenCalled()
  })
})

describe('LibraryDetailPane — the status line for refused or empty actions', () => {
  function withRefs() {
    readsFrom({
      'team/a.md': readOk('team/a.md', { presets_direct: ['team/base.yaml'], agents_direct: [{ id: 'id-7', name: 'reviewer' }] }),
    })
  }
  const refusal = (code: string) => new BusCommandError({ code: 'CONFLICT', message: 'm', args: { code, args: {} } })

  it('an agent with no open preset slot says so', async () => {
    withRefs()
    shell.focusLast.mockImplementation(async () => false)
    renderPane(view(['team/a.md'], ['instruction']))
    await openToggles(['detail.agents'])
    await advance(READ_SETTLE_MS)
    fireEvent.click(screen.getByRole('button', { name: 'reviewer' }))
    await advance(0)
    expect(screen.getByRole('status').textContent).toBe('No preset slot is open for this agent.')
  })

  it("a refused reveal, focusLast or toggle write shows its reason", async () => {
    withRefs()
    shell.focusLast.mockImplementation(async () => {
      throw refusal('not-found')
    })
    const { actions } = renderPane(view(['team/a.md'], ['instruction']))
    vi.mocked(actions.reveal).mockImplementation(async () => {
      throw refusal('path-through-link')
    })
    vi.mocked(actions.setCollapse).mockImplementation(async () => {
      throw refusal('library-unavailable')
    })
    await openToggles(['detail.presets', 'detail.agents'])
    await advance(READ_SETTLE_MS)
    fireEvent.click(screen.getByRole('button', { name: 'team/base.yaml' }))
    await advance(0)
    expect(screen.getByRole('status').textContent).toBe('This preset could not be shown: its path goes through a link')
    fireEvent.click(screen.getByRole('button', { name: 'reviewer' }))
    await advance(0)
    expect(screen.getByRole('status').textContent).toBe('This agent’s preset slot could not be shown: it is no longer there')
    fireEvent.click(screen.getByRole('button', { name: 'Presets 1' }))
    await advance(0)
    expect(screen.getByRole('status').textContent).toBe(
      'This list could not be opened or closed: its library folder cannot be read',
    )
  })
})

describe('LibraryDetailPane — library markdown is untrusted (Markdown untrusted)', () => {
  it('a link is plain text that cannot navigate, and an image shows its alt text and loads nothing', async () => {
    readsFrom({
      'team/a.md': readOk('team/a.md', {
        text: text('See [the site](https://example.invalid/x) and <https://auto.invalid>\n\n![a diagram](https://img.invalid/d.png)\n'),
      }),
    })
    const { container } = renderPane(view(['team/a.md'], ['instruction']))
    await advance(READ_SETTLE_MS)
    expect(container.querySelector('a')).toBeNull()
    expect(container.querySelector('img')).toBeNull()
    expect(screen.getByText('the site').tagName).toBe('SPAN')
    expect(screen.getByText('https://auto.invalid').tagName).toBe('SPAN')
    expect(screen.getByText('a diagram').tagName).toBe('SPAN')
  })
})

describe('LibraryDetailPane — two panes in one window', () => {
  it('give their toggle lists distinct ids', async () => {
    readsFrom({ 'team/a.md': readOk('team/a.md', { presets_direct: ['team/base.yaml'] }) })
    renderPane(view(['team/a.md'], ['instruction']))
    renderPane(view(['team/a.md'], ['instruction']))
    await openToggles(['detail.presets'])
    await advance(READ_SETTLE_MS)
    const buttons = screen.getAllByRole('button', { name: 'Presets 1' })
    const ids = buttons.map(b => b.getAttribute('aria-controls'))
    expect(ids).toHaveLength(2)
    expect(ids[0]).not.toBe(ids[1])
    for (const id of ids) expect(document.getElementById(id ?? '')).not.toBeNull()
  })
})

describe('LibraryDetailPane — the body by kind (PRD R15 · SD27 · SD33)', () => {
  it('a file that does not read shows its raw text with ⛔ on the failing line and no problem text', async () => {
    readsFrom({
      'team/p.yaml': readOk(
        'team/p.yaml',
        { text: text('name: p\nitems: [\n', { problem: { code: 'yaml-syntax', args: { why: 'unclosed' }, line: 2 } }) },
        { kind: 'Preset' },
      ),
    })
    renderPane(view(['team/p.yaml'], ['preset']))
    await advance(READ_SETTLE_MS)
    const marked = document.querySelector('[data-problem-line]')
    expect(marked?.getAttribute('data-problem-line')).toBe('2')
    expect(marked?.textContent).toBe('⛔items: [')
    expect(screen.getByText('No description')).toBeTruthy()
    expect(screen.queryByText(/unclosed|yaml-syntax/)).toBeNull()
  })

  it('past the cut no line is marked', async () => {
    readsFrom({
      'team/p.yaml': readOk(
        'team/p.yaml',
        { text: text('name: p\n', { problem: { code: 'yaml-syntax', args: {}, line: 1 }, problem_past_cut: true, truncated: true }) },
        { kind: 'Preset', description: 'Team preset' },
      ),
    })
    renderPane(view(['team/p.yaml'], ['preset']))
    await advance(READ_SETTLE_MS)
    expect(document.querySelector('[data-problem-line]')).toBeNull()
    expect(screen.getByText('Team preset')).toBeTruthy()
  })

  it('settings show their description and backend fields above the raw text', async () => {
    readsFrom({
      'team/s.yaml': readOk(
        'team/s.yaml',
        { settings_fields: ['claude', 'codex'], text: text('claude: {}\n') },
        { kind: 'Settings', description: 'Quiet mode' },
      ),
    })
    renderPane(view(['team/s.yaml'], ['settings']))
    await advance(READ_SETTLE_MS)
    expect(screen.getByText('Quiet mode')).toBeTruthy()
    expect(screen.getByText('Backend fields: claude, codex')).toBeTruthy()
    expect(document.querySelector('[data-raw-text]')?.textContent).toBe('claude: {}\n')
  })

  it('past 64 KB shows the start and "Open in editor", which opens the item through the shell', async () => {
    readsFrom({ 'team/big.md': readOk('team/big.md', { text: text('# Big', { truncated: true, size: 70000 }) }) })
    os.openPath.mockImplementation(async () => ({ outcome: 'revealed', why: 'type_not_opened' }))
    renderPane(view(['team/big.md'], ['instruction']))
    await advance(READ_SETTLE_MS)
    expect(screen.getByText('Showing the first 64 KB.')).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Open in editor' }))
    await advance(0)
    expect(os.openPath).toHaveBeenCalledWith({ path: 'team/big.md', skill_folder: null })
    expect(screen.getByRole('status').textContent).toBe('This file type is not opened here, so its folder was shown instead.')
  })

  it('not text = its size and "Open in editor"; without an open target, no button', async () => {
    readsFrom({
      'team/bin.md': readOk('team/bin.md', { text: text('', { text: null, size: 2048 }) }),
      'team/odd.md': readOk('team/odd.md', { text: text('', { text: null, size: 10 }), open: null }),
    })
    const { show } = renderPane(view(['team/bin.md'], ['instruction']))
    await advance(READ_SETTLE_MS)
    expect(screen.getByText('Not a text file — 2 KB.')).toBeTruthy()
    expect(screen.getByRole('button', { name: 'Open in editor' })).toBeTruthy()
    show(view(['team/odd.md'], ['instruction']))
    await advance(READ_SETTLE_MS)
    expect(screen.getByText('Not a text file — 10 bytes.')).toBeTruthy()
    expect(screen.queryByRole('button', { name: 'Open in editor' })).toBeNull()
  })

  it('on a phone nothing opens a file: no "Open in editor"', async () => {
    document.documentElement.dataset.device = 'phone'
    try {
      readsFrom({ 'team/bin.md': readOk('team/bin.md', { text: text('', { text: null, size: 2048 }) }) })
      renderPane(view(['team/bin.md'], ['instruction']))
      await advance(READ_SETTLE_MS)
      expect(screen.getByText('Not a text file — 2 KB.')).toBeTruthy()
      expect(screen.queryByRole('button', { name: 'Open in editor' })).toBeNull()
    } finally {
      delete document.documentElement.dataset.device
    }
  })

  it('a refused open is worded', async () => {
    readsFrom({ 'team/big.md': readOk('team/big.md', { text: text('# Big', { truncated: true }) }) })
    os.openPath.mockImplementation(async () => {
      throw { code: 'outside-mount', args: {} }
    })
    renderPane(view(['team/big.md'], ['instruction']))
    await advance(READ_SETTLE_MS)
    fireEvent.click(screen.getByRole('button', { name: 'Open in editor' }))
    await advance(0)
    expect(screen.getByRole('status').textContent).toBe('This file could not be opened: the file lies outside its library folder')
  })
})

describe('LibraryDetailPane — a skill and its files (PRD SD31)', () => {
  function skillDaemon() {
    daemon.busCommand.mockImplementation(async (name, args) => {
      const a = args as { path?: string; folder?: string; cursor?: string | null }
      if (name === 'library.read') {
        return readOk('team/review', { text: text('---\nname: review\n---\n# Review skill\n') }, { kind: 'Skill', name: 'review' })
      }
      if (name === 'library.skillMembers') {
        return a.cursor == null
          ? {
              folder: 'team/review',
              rows: [{ name: 'SKILL.md', path: 'team/review/SKILL.md', size: 40, item: true }],
              cursor: 'next',
              partial: true,
              unlisted: [],
            }
          : {
              folder: 'team/review',
              rows: [
                { name: 'z.txt', path: 'team/review/z.txt', size: 3, item: false },
                { name: 'a.md', path: 'team/review/refs/a.md', size: 9, item: false },
              ],
              cursor: null,
              partial: false,
              unlisted: [],
            }
      }
      if (name === 'library.skillMember') {
        return { path: a.path, text: text('# Member A'), open: { mount: 'team', mount_root: 'C:/lib/team', rel: 'review/refs/a.md', target: 't' } }
      }
      return {}
    })
  }

  it("walks every page of the skill's files, sorted by path, and counts them on the Files toggle", async () => {
    skillDaemon()
    renderPane(view(['team/review'], ['skill']))
    await openToggles(['detail.files'])
    await advance(READ_SETTLE_MS)
    expect(calls('library.skillMembers')).toEqual([
      { folder: 'team/review', cursor: null },
      { folder: 'team/review', cursor: 'next' },
    ])
    expect(screen.getByRole('button', { name: 'Files 3' })).toBeTruthy()
    expect(screen.getAllByRole('option').map(o => o.textContent)).toEqual(['SKILL.md', 'refs/a.md', 'z.txt'])
    expect(screen.getByRole('heading', { level: 1 }).textContent).toBe('Review skill')
  })

  it("a click shows that file in the body; a double-click opens it with its skill folder", async () => {
    skillDaemon()
    renderPane(view(['team/review'], ['skill']))
    await openToggles(['detail.files'])
    await advance(READ_SETTLE_MS)
    const fileA = screen.getByRole('option', { name: 'refs/a.md' })
    fireEvent.click(fileA)
    await advance(0)
    expect(calls('library.skillMember')).toEqual([{ folder: 'team/review', path: 'team/review/refs/a.md' }])
    expect(screen.getByRole('option', { name: 'refs/a.md' }).getAttribute('aria-selected')).toBe('true')
    expect(screen.getByRole('heading', { level: 1 }).textContent).toBe('Member A')
    fireEvent.doubleClick(screen.getByRole('option', { name: 'refs/a.md' }))
    await advance(0)
    expect(os.openPath).toHaveBeenCalledWith({ path: 'team/review/refs/a.md', skill_folder: 'team/review' })
  })

  it('on a phone a tap shows the file and opens it nowhere else', async () => {
    document.documentElement.dataset.device = 'phone'
    mainPointer('finger')
    try {
      skillDaemon()
      renderPane(view(['team/review'], ['skill']))
      await openToggles(['detail.files'])
      await advance(READ_SETTLE_MS)
      tap(screen.getByRole('option', { name: 'refs/a.md' }), 1000)
      await advance(0)
      expect(screen.getByRole('option', { name: 'refs/a.md' }).getAttribute('aria-selected')).toBe('true')
      expect(os.openPath).not.toHaveBeenCalled()
    } finally {
      vi.unstubAllGlobals()
      delete document.documentElement.dataset.device
    }
  })

  it("another file already read does not take over the code block element of the file shown before (its scroll and copied mark)", async () => {
    skillDaemon()
    const members = daemon.busCommand.getMockImplementation()!
    daemon.busCommand.mockImplementation(async (name, args) => {
      const out = await members(name, args)
      if (name !== 'library.skillMember') return out
      const { path } = args as { path: string }
      return { ...(out as object), text: text(`\`\`\`js\n// ${path}\n\`\`\`\n`) }
    })
    renderPane(view(['team/review'], ['skill']))
    await openToggles(['detail.files'])
    await advance(READ_SETTLE_MS)
    const codeBlock = () => document.querySelector('[data-detail-body] .chat-markdown pre')
    fireEvent.click(screen.getByRole('option', { name: 'refs/a.md' }))
    await advance(0)
    fireEvent.click(screen.getByRole('option', { name: 'SKILL.md' }))
    await advance(0)
    const shownBefore = codeBlock()
    expect(shownBefore?.textContent).toContain('team/review/SKILL.md')

    // No time passes: this file comes from the cache, so nothing empties the body in between.
    fireEvent.click(screen.getByRole('option', { name: 'refs/a.md' }))
    expect(codeBlock()?.textContent).toContain('team/review/refs/a.md')
    expect(codeBlock()).not.toBe(shownBefore)
  })

  it('the file shown keeps the inactive fill while the focus is outside the file list, the active fill while the list holds it (C11 · R10)', async () => {
    skillDaemon()
    renderPane(view(['team/review'], ['skill']))
    await openToggles(['detail.files'])
    await advance(READ_SETTLE_MS)
    const { active, inactive } = selectionFills(fileLinesCss)
    expect(classSpecificity(active)).toBeGreaterThan(classSpecificity(inactive))
    expect(detailPaneSource).toMatch(/^import '\.\/fileLines\.css'$/m)
    const fileA = () => screen.getByRole('option', { name: 'refs/a.md' })
    const look = () => ({ active: fileA().matches(active), inactive: fileA().matches(inactive) })
    fireEvent.click(fileA())
    await advance(0)
    expect(look()).toEqual({ active: false, inactive: true })
    act(() => screen.getByRole('option', { name: 'z.txt' }).focus())
    expect(look()).toEqual({ active: true, inactive: true })
    act(() => screen.getByRole('button', { name: 'Files 3' }).focus())
    expect(look()).toEqual({ active: false, inactive: true })
    expect(screen.getByRole('option', { name: 'z.txt' }).matches(inactive)).toBe(false)
  })

  // The fill is read from where the focus is (`:has(:focus)` in fileLines.css): a focused row the list loses (renamed, then refreshed) does not leave it active.
  it('the file shown goes back to the inactive fill when the focused file row is removed by a refresh (C11 · R10)', async () => {
    skillDaemon()
    renderPane(view(['team/review'], ['skill']))
    await openToggles(['detail.files'])
    await advance(READ_SETTLE_MS)
    const { active, inactive } = selectionFills(fileLinesCss)
    const fileA = () => screen.getByRole('option', { name: 'refs/a.md' })
    fireEvent.click(fileA())
    await advance(0)
    act(() => screen.getByRole('option', { name: 'z.txt' }).focus())
    expect(fileA().matches(active)).toBe(true)
    const answer = daemon.busCommand.getMockImplementation()!
    daemon.busCommand.mockImplementation(async (name, args) => {
      const out = (await answer(name, args)) as { rows?: { path: string }[] }
      return name === 'library.skillMembers' && out.rows ? { ...out, rows: out.rows.filter(r => r.path !== 'team/review/z.txt') } : out
    })
    await act(async () => {
      void invalidateLibrary()
    })
    await advance(READ_SETTLE_MS)
    expect(screen.queryByRole('option', { name: 'z.txt' })).toBeNull()
    expect(fileA().getAttribute('aria-selected')).toBe('true')
    expect({ active: fileA().matches(active), inactive: fileA().matches(inactive) }).toEqual({ active: false, inactive: true })
  })

  it('by keyboard: one tab stop, ↑ / ↓ move, Enter shows the file, Enter again or Ctrl+Enter opens it', async () => {
    skillDaemon()
    renderPane(view(['team/review'], ['skill']))
    await openToggles(['detail.files'])
    await advance(READ_SETTLE_MS)
    const tabStops = () => screen.getAllByRole('option').filter(o => o.tabIndex === 0).map(o => o.textContent)
    expect(tabStops()).toEqual(['SKILL.md'])
    const first = screen.getByRole('option', { name: 'SKILL.md' })
    first.focus()
    fireEvent.keyDown(first, { key: 'ArrowDown' })
    const fileA = screen.getByRole('option', { name: 'refs/a.md' })
    expect(document.activeElement).toBe(fileA)
    expect(tabStops()).toEqual(['refs/a.md'])
    fireEvent.keyDown(fileA, { key: 'Enter' })
    await advance(0)
    expect(calls('library.skillMember')).toEqual([{ folder: 'team/review', path: 'team/review/refs/a.md' }])
    expect(os.openPath).not.toHaveBeenCalled()
    fireEvent.keyDown(screen.getByRole('option', { name: 'refs/a.md' }), { key: 'Enter' })
    await advance(0)
    expect(os.openPath).toHaveBeenCalledWith({ path: 'team/review/refs/a.md', skill_folder: 'team/review' })
    fireEvent.keyDown(screen.getByRole('option', { name: 'refs/a.md' }), { key: 'ArrowDown' })
    const last = screen.getByRole('option', { name: 'z.txt' })
    fireEvent.keyDown(last, { key: 'Enter', ctrlKey: true })
    await advance(0)
    expect(os.openPath).toHaveBeenLastCalledWith({ path: 'team/review/z.txt', skill_folder: 'team/review' })
    fireEvent.keyDown(last, { key: 'ArrowUp' })
    expect(document.activeElement).toBe(screen.getByRole('option', { name: 'refs/a.md' }))
  })

  it('holding Enter previews the file once and never opens it — only a fresh press opens', async () => {
    skillDaemon()
    renderPane(view(['team/review'], ['skill']))
    await openToggles(['detail.files'])
    await advance(READ_SETTLE_MS)
    fireEvent.keyDown(screen.getByRole('option', { name: 'refs/a.md' }), { key: 'Enter' })
    await advance(0)
    for (let i = 0; i < 3; i++) {
      fireEvent.keyDown(screen.getByRole('option', { name: 'refs/a.md' }), { key: 'Enter', repeat: true })
      fireEvent.keyDown(screen.getByRole('option', { name: 'refs/a.md' }), { key: 'Enter', ctrlKey: true, repeat: true })
    }
    await advance(0)
    expect(calls('library.skillMember')).toEqual([{ folder: 'team/review', path: 'team/review/refs/a.md' }])
    expect(os.openPath).not.toHaveBeenCalled()
    fireEvent.keyDown(screen.getByRole('option', { name: 'refs/a.md' }), { key: 'Enter' })
    await advance(0)
    expect(os.openPath).toHaveBeenCalledTimes(1)
  })
})

describe('LibraryDetailPane — the header Graph button (OD6 · Q10)', () => {
  it("an item's header ends with Graph (icon + label), which shows it in the reference graph", async () => {
    readsFrom({ 'team/a.md': readOk('team/a.md') })
    renderPane(view(['team/a.md'], ['instruction']))
    await advance(READ_SETTLE_MS)
    const button = screen.getByRole('button', { name: 'Graph' })
    expect(button.getAttribute('title')).toBe('Show in reference graph')
    expect(button.querySelector('svg')).not.toBeNull()
    // The right end: after the heading, in the same header row.
    const header = document.querySelector('[data-detail-header]')!
    expect(header.textContent).toBe('a.md')
    // The right end: the last child of the one header row that holds the heading.
    const headerRow = button.parentElement!
    expect(headerRow.contains(header)).toBe(true)
    expect(headerRow.lastElementChild).toBe(button)
    expect(headerRow.firstElementChild!.contains(header)).toBe(true)
    fireEvent.click(button)
    expect(graph.show).toHaveBeenCalledWith({ item: 'team/a.md' })
  })

  it('a failure shows in the status line', async () => {
    readsFrom({ 'team/a.md': readOk('team/a.md') })
    graph.show.mockImplementation(async () => {
      throw new Error('no viewer')
    })
    renderPane(view(['team/a.md'], ['instruction']))
    await advance(READ_SETTLE_MS)
    fireEvent.click(screen.getByRole('button', { name: 'Graph' }))
    await advance(0)
    expect(screen.getByRole('status').textContent).toBe('a.md could not be shown in the reference graph: no viewer')
  })

  it('a folder, a file of no kind and the editor row card (no showInGraph link) have no Graph button', async () => {
    renderPane(view(['team/docs'], ['folder']))
    await advance(READ_SETTLE_MS * 2)
    expect(screen.queryByRole('button', { name: 'Graph' })).toBeNull()
    cleanup()

    readsFrom({ 'team/x.bin': readOk('team/x.bin', {}, { kind: null }) })
    renderPane(view(['team/x.bin'], ['file']))
    await advance(READ_SETTLE_MS)
    expect(document.querySelector('[data-detail-header]')!.textContent).toBe('x.bin')
    expect(screen.queryByRole('button', { name: 'Graph' })).toBeNull()
    cleanup()

    readsFrom({ 'team/a.md': readOk('team/a.md') })
    render(
      <LibraryQueryProvider>
        <ItemDetail
          path="team/a.md"
          status={statusOf()}
          links={{ revealPreset: async () => {}, showAgent: async () => true, setCollapse: async () => {} }}
        />
      </LibraryQueryProvider>,
    )
    await advance(READ_SETTLE_MS)
    expect(document.querySelector('[data-detail-header]')!.textContent).toBe('a.md')
    expect(screen.queryByRole('button', { name: 'Graph' })).toBeNull()
  })
})

describe('LibraryDetailPane — round 1: graph NOT_FOUND and the agent-link rule (SD17 · CP5)', () => {
  afterEach(() => __resetRegistryForTest())

  it('an item the graph has no node for says it is not in the reference graph', async () => {
    readsFrom({ 'team/a.md': readOk('team/a.md') })
    graph.show.mockRejectedValue(new CommandFailure('NOT_FOUND', 'item not in graph'))
    renderPane(view(['team/a.md'], ['instruction']))
    await advance(READ_SETTLE_MS)
    fireEvent.click(screen.getByRole('button', { name: 'Graph' }))
    await advance(0)
    expect(screen.getByRole('status').textContent).toBe('Not in the reference graph')
  })

  it('an agent with no open preset slot selects its agent tree row (agentTree.select); selected: false says so', async () => {
    readsFrom({ 'team/a.md': readOk('team/a.md', { agents_direct: [{ id: 'id-7', name: 'reviewer' }] }) })
    shell.focusLast.mockImplementation(async () => false)
    let answer = { selected: true }
    const select = vi.fn(async () => answer)
    register({ id: 'agentTree.select', title: () => 'select', run: select })
    renderPane(view(['team/a.md'], ['instruction']))
    await openToggles(['detail.agents'])
    await advance(READ_SETTLE_MS)
    fireEvent.click(screen.getByRole('button', { name: 'reviewer' }))
    await advance(0)
    expect(shell.focusLast).toHaveBeenCalledWith('id-7')
    expect(select).toHaveBeenCalledWith({ agent: 'id-7' }, { human: true })
    expect(screen.queryByRole('status')).toBeNull()

    answer = { selected: false }
    fireEvent.click(screen.getByRole('button', { name: 'reviewer' }))
    await advance(0)
    expect(screen.getByRole('status').textContent).toBe('No preset slot is open for this agent.')
  })
})

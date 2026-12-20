import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { useCallback, useRef, useState } from 'react'
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'

const daemon = vi.hoisted(() => ({
  busCommand: vi.fn(async (_name: string, _args: unknown): Promise<unknown> => ({})),
}))
vi.mock('../../api/clientFactory', () => ({
  agentClient: { busCommand: (name: string, args: unknown) => daemon.busCommand(name, args) },
}))
const shell = vi.hoisted(() => ({
  invoke: vi.fn(async (_cmd: string): Promise<unknown> => ({})),
  handlers: new Map<string, (e: { payload: unknown }) => void>(),
}))
vi.mock('@tauri-apps/api/core', () => ({ invoke: (cmd: string) => shell.invoke(cmd) }))
vi.mock('@tauri-apps/api/event', () => ({
  listen: async (event: string, handler: (e: { payload: unknown }) => void) => {
    shell.handlers.set(event, handler)
    return () => {}
  },
}))

import { BusCommandError } from '../../api/agentClient'
import { installFakeDraftShell, removeFakeDraftShell, type FakeDraftShell } from '../../api/testing/fakeDraftShell'
import type { LibraryListOk, LibraryRelinkOk, PresetGetOk } from '../../api/busTypes'
import type { ViewStates } from '../../../src-tauri/bindings/ViewStates'
import { installKeybindings } from '../../commands/keybindings'
import { __resetRegistryForTest } from '../../commands/registry'
import { clearLibraryQueriesForTest, LibraryQueryProvider } from '../../slots/library/libraryQueries'
import {
  installLibraryViewStore,
  refreshLibraryViewStates,
  resetLibraryViewStoreForTest,
} from '../../slots/library/libraryViewStore'
import { RelinkButton, RESULT_CLEAR_MS, usePresetAdding } from './AddItemsPopover'
import EditorSection from './EditorSection'
import PresetEditor, { type SelectedRow } from './PresetEditor'
import { untilDrawn } from './testing/untilDrawn'
import { applyEdit, emptyView, entryArgs, shownLists, takeEntry, type DraftEdit, type DraftLists, type EntrySection } from './presetDraft'
import { SEARCH_DELAY_MS, type SearchRow } from './SearchList'

// The virtual window draws the rows that fit the scroll box's height; jsdom lays nothing out.
const clientHeight = Object.getOwnPropertyDescriptor(HTMLElement.prototype, 'clientHeight')
beforeAll(() => {
  Object.defineProperty(HTMLElement.prototype, 'clientHeight', { configurable: true, get: () => 600 })
})
afterAll(() => {
  if (clientHeight) Object.defineProperty(HTMLElement.prototype, 'clientHeight', clientHeight)
})

const ROOT = 'team/p.yaml'
const SECTIONS: EntrySection[] = ['presets', 'instructions', 'skills']

function lists(over: Partial<DraftLists> = {}): DraftLists {
  return { presets: [], instructions: [], skills: [], hooks: [], settings: [], folders: [], ...over }
}
const entry = (path: string) => ({ path, backend: null })

function searchRow(path: string, kind: SearchRow['kind'] = 'Skill', description = ''): SearchRow {
  return { path, kind, name: path.split('/').pop()!, references: 0, description }
}

const slotMenu = vi.fn()
let drafts: FakeDraftShell

/** The editor-side state the hook is wired into: a draft, the section headers, a [Relink] per row, and the layer. */
let shown: DraftLists = lists()
function Harness({ start, selected = null, readOnly = false }: { start: DraftLists; selected?: SelectedRow | null; readOnly?: boolean }) {
  const rootRef = useRef<HTMLDivElement>(null)
  const [draft, setDraft] = useState(() =>
    takeEntry(emptyView(ROOT), {
      daemon_id: 'd',
      path: ROOT,
      rev: 1,
      current: entryArgs(start),
      baseline: entryArgs(start),
      base_rev: 'r1',
      dirty: false,
      saving: false,
      baseline_unknown: false,
    }),
  )
  const dispatch = useCallback((edit: DraftEdit) => setDraft(d => applyEdit(d, edit)), [])
  const now = shownLists(draft)!
  shown = now
  const adding = usePresetAdding({ rootRef, presetPath: ROOT, lists: now, selected, readOnly, dispatch })
  return (
    <div ref={rootRef} data-library-slot="1" tabIndex={-1} onContextMenu={slotMenu}>
      {adding.layer}
      {SECTIONS.map(section => (
        <EditorSection key={section} section={section} title={section} conflicts={[]} {...adding.sectionProps(section)}>
          {now[section].map((e, index) => (
            // Keyed by place, as the editor's rows: a relinked row keeps its element.
            <div key={index} role="listitem" tabIndex={0} aria-label={e.path}>
              {e.path}
              {adding.relink ? <RelinkButton name={e.path} onOpen={anchor => adding.relink!(section, e.path, anchor)} /> : null}
            </div>
          ))}
        </EditorSection>
      ))}
    </div>
  )
}

/** One library number's notice with its selection. */
function libraryNotice(number: number, selection: string[], kinds: string[]) {
  return {
    revision: 1,
    number,
    state: {
      folder: null,
      selection,
      selection_kinds: kinds,
      expanded: [],
      show_builtin: true,
      widths: [],
      sort_column: null,
      sort_descending: false,
      filter: [],
    },
    can_back: false,
    can_forward: false,
  }
}

/** `view_states`: the numbers' selections; the summary lists them in the order given (most recently focused first). */
function viewStates(revision: number, libraries: [number, string[], string[]][]): ViewStates {
  return {
    revision,
    libraries: libraries.map(([n, selection, kinds]) => ({ ...libraryNotice(n, selection, kinds), revision })),
    library_collapse: {},
    agent_presets: { working_folder: false, presets: false },
    selection: { revision, libraries: libraries.map(([number, , kinds]) => ({ number, kinds, touched_at: null })) },
  }
}

let states: ViewStates = viewStates(1, [])
let listRows: SearchRow[] = []
const answers = new Map<string, unknown>()
const calls = (name: string) => daemon.busCommand.mock.calls.filter(([n]) => n === name).map(([, args]) => args)

async function advance(ms = 0) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms)
  })
}

async function mount(props: Parameters<typeof Harness>[0]) {
  await act(async () => {
    await installLibraryViewStore()
    await refreshLibraryViewStates()
  })
  render(
    <LibraryQueryProvider>
      <Harness {...props} />
    </LibraryQueryProvider>,
  )
  await advance()
}

async function search(text: string) {
  fireEvent.change(screen.getByRole('searchbox'), { target: { value: text } })
  await advance(SEARCH_DELAY_MS)
  await advance()
}

/** The result row of the item named `name` (the last part of its path). */
const option = (name: string) => screen.getAllByRole('option').find(o => o.getAttribute('data-search-path')?.split('/').pop() === name)!
const addSelected = (section: string) => within(screen.getByRole('region', { name: section })).getAllByRole('button')[1] as HTMLButtonElement

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
  resetLibraryViewStoreForTest()
  states = viewStates(1, [])
  listRows = []
  answers.clear()
  slotMenu.mockClear()
  answers.set('library.status', { root_generation: 7, daemon_id: 'd' })
  drafts = installFakeDraftShell()
  answers.set('library.refresh', { changed: 0, problems: [], no_kind: [], skipped_links: [], errors: [] })
  shell.invoke.mockReset()
  shell.invoke.mockImplementation(async cmd => {
    if (cmd === 'view_states') return states
    throw new Error(`unexpected invoke ${cmd}`)
  })
  daemon.busCommand.mockReset()
  daemon.busCommand.mockImplementation(async (name, args) => {
    if (name === 'library.list') {
      const answer: LibraryListOk = { rows: (args as { query: string | null }).query === null ? [] : listRows, folders: [], unavailable: [] }
      return answer
    }
    const value = answers.get(name)
    if (value === undefined) throw new Error(`unexpected ${name}`)
    if (value instanceof Error) throw value
    return typeof value === 'function' ? (value as (a: unknown) => unknown)(args) : value
  })
})

afterEach(() => {
  cleanup()
  removeFakeDraftShell()
  clearLibraryQueriesForTest()
  vi.useRealTimers()
})

describe('⇐ — add the selection of the library slot touched last', () => {
  it('is off with "Select a skill in a library slot first" when only the editor\'s own slot has a skill selected', async () => {
    states = viewStates(1, [
      [1, ['team/a'], ['skill']],
      [2, ['team/rules.md'], ['instruction']],
    ])
    await mount({ start: lists() })
    expect(addSelected('skills').disabled).toBe(true)
    expect(addSelected('skills').title).toBe('Select a skill in a library slot first')
    expect(addSelected('instructions').disabled).toBe(false)
    expect(addSelected('instructions').title).toBe('Add selected instruction')
  })

  it('takes only the slot touched last: a skill selected in a slot touched earlier does not count', async () => {
    states = viewStates(1, [
      [3, ['team/rules.md'], ['instruction']],
      [2, ['team/a'], ['skill']],
    ])
    await mount({ start: lists() })
    expect(addSelected('skills').disabled).toBe(true)
  })

  it('re-reads the view states, then adds that slot\'s selection after the insertion point', async () => {
    states = viewStates(1, [[2, ['team/old'], ['skill']]])
    const selected: SelectedRow = { key: 'team/b', path: 'team/b', section: 'skills', chain: [], index: 0 }
    await mount({ start: lists({ skills: [entry('team/b'), entry('team/c')] }), selected })
    // The selection changed in a window that does not show it here: the add reads it afresh.
    states = viewStates(2, [[2, ['team/x', 'team/y'], ['skill']]])
    shell.invoke.mockClear()
    fireEvent.click(addSelected('skills'))
    await advance()
    expect(shell.invoke).toHaveBeenCalledWith('view_states')
    expect(shown.skills.map(e => e.path)).toEqual(['team/b', 'team/x', 'team/y', 'team/c'])
    expect(screen.queryByRole('status')).toBeNull()
  })

  it('a mixed selection: each path\'s kind from its row; a partial add says what went in and why the rest did not', async () => {
    states = viewStates(1, [[2, ['team/x', 'team/rules.md', 'team/have'], ['skill', 'instruction']]])
    answers.set('library.read', (args: { path: string }) => ({
      row: searchRow(args.path, args.path.endsWith('.md') ? 'Instruction' : 'Skill'),
    }))
    await mount({ start: lists({ skills: [entry('team/have')] }) })
    fireEvent.click(addSelected('skills'))
    await advance()
    expect(calls('library.read').map(a => (a as { path: string }).path)).toEqual(['team/x', 'team/rules.md', 'team/have'])
    expect(shown.skills.map(e => e.path)).toEqual(['team/have', 'team/x'])
    expect(screen.getByRole('status').textContent).toBe('1 added · 1 could not be added (another kind) · 1 already added')
  })

  it('a preset never adds itself (cycle)', async () => {
    states = viewStates(1, [[2, [ROOT, 'team/q.yaml'], ['preset']]])
    await mount({ start: lists() })
    fireEvent.click(addSelected('presets'))
    await advance()
    expect(shown.presets.map(e => e.path)).toEqual(['team/q.yaml'])
    expect(screen.getByRole('status').textContent).toBe('1 added · 1 could not be added (cycle)')
  })

  it('a mixed selection where one read fails still adds the others and names what could not be read', async () => {
    states = viewStates(1, [[2, ['team/x', 'team/gone', 'team/rules.md'], ['skill', 'instruction']]])
    answers.set('library.read', (args: { path: string }) => {
      if (args.path === 'team/gone') throw new BusCommandError({ code: 'NOT_FOUND', message: 'gone', args: { code: 'not-found' } })
      return { row: searchRow(args.path, args.path.endsWith('.md') ? 'Instruction' : 'Skill') }
    })
    await mount({ start: lists() })
    fireEvent.click(addSelected('skills'))
    await advance()
    expect(shown.skills.map(e => e.path)).toEqual(['team/x'])
    expect(screen.getByRole('status').textContent).toBe(
      '1 added · 1 could not be read (the chosen item is no longer there) · 1 could not be added (another kind)',
    )
    // It names a failure: a warning, which stays until the next action.
    await advance(RESULT_CLEAR_MS)
    expect(screen.getByRole('status').textContent).toContain('1 could not be read')
  })

  it('a second ⇐ clicked before the first one\'s reads landed counts what went in: its copy is named as already added', async () => {
    states = viewStates(1, [[2, ['team/x', 'team/rules.md'], ['skill', 'instruction']]])
    answers.set('library.read', (args: { path: string }) => ({ row: searchRow(args.path, args.path.endsWith('.md') ? 'Instruction' : 'Skill') }))
    await mount({ start: lists() })
    fireEvent.click(addSelected('skills'))
    fireEvent.click(addSelected('skills'))
    await advance()
    expect(shown.skills.map(e => e.path)).toEqual(['team/x'])
    expect(screen.getByRole('status').textContent).toBe('0 added · 1 could not be added (another kind) · 1 already added')
  })

  it("takes the selection from its own read: a newer notice that landed before the read's reply does not replace it", async () => {
    states = viewStates(1, [[2, ['team/x'], ['skill']]])
    await mount({ start: lists() })
    let reply!: () => void
    const replied = new Promise<void>(resolve => {
      reply = resolve
    })
    shell.invoke.mockImplementation(async cmd => {
      if (cmd !== 'view_states') throw new Error(`unexpected invoke ${cmd}`)
      await replied
      return viewStates(2, [[2, ['team/x'], ['skill']]])
    })
    fireEvent.click(addSelected('skills'))
    // Library 2's selection changes after the shell answered the read: its notice lands before the reply.
    act(() => shell.handlers.get('library-view:updated')?.({ payload: { ...libraryNotice(2, ['team/z'], ['skill']), revision: 3 } }))
    reply()
    await advance()
    expect(shown.skills.map(e => e.path)).toEqual(['team/x'])
  })

  it('a failed fresh read of the view states adds nothing from the copy held here and says why', async () => {
    states = viewStates(1, [[2, ['team/x'], ['skill']]])
    await mount({ start: lists() })
    const quiet = vi.spyOn(console, 'error').mockImplementation(() => {})
    shell.invoke.mockImplementation(async () => {
      throw new Error('layout lock poisoned')
    })
    fireEvent.click(addSelected('skills'))
    await advance()
    expect(shown.skills).toEqual([])
    expect(screen.getByRole('status').textContent).toBe(
      'The selection of Library 2 could not be read: Error: layout lock poisoned',
    )
    quiet.mockRestore()
  })
})

describe('"+" — the add popover', () => {
  it('opens with the cursor in the search of that kind; each pick goes into the draft in pick order after the insertion point', async () => {
    listRows = [searchRow('team/x', 'Skill', 'Does x'), searchRow('team/y'), searchRow('team/b')]
    const selected: SelectedRow = { key: 'team/b', path: 'team/b', section: 'skills', chain: [], index: 0 }
    await mount({ start: lists({ skills: [entry('team/b'), entry('team/c')] }), selected })
    fireEvent.click(screen.getByRole('button', { name: 'Add to skills' }))
    const popover = screen.getByRole('dialog', { name: 'Search skills' })
    expect(document.activeElement).toBe(within(popover).getByRole('searchbox'))
    await search('x')
    expect(calls('library.list').slice(-1)[0]).toEqual({ folder: null, query: 'x', kinds: ['Skill'] })
    expect(option('b').textContent).toContain('Already added')
    fireEvent.click(option('x'))
    fireEvent.click(option('y'))
    expect(shown.skills.map(e => e.path)).toEqual(['team/b', 'team/x', 'team/y', 'team/c'])
    // What went in is checked off and cannot be picked again.
    expect(option('x').getAttribute('aria-selected')).toBe('true')
    expect(option('x').getAttribute('aria-disabled')).toBe('true')
  })

  it('a preset cannot pick itself', async () => {
    listRows = [searchRow(ROOT, 'Preset'), searchRow('team/q.yaml', 'Preset')]
    await mount({ start: lists() })
    fireEvent.click(screen.getByRole('button', { name: 'Add to presets' }))
    await search('yaml')
    expect(option('p.yaml').textContent).toContain('A preset cannot include itself')
    fireEvent.click(option('p.yaml'))
    expect(shown.presets).toEqual([])
  })

  it('closes on a press outside it and on Esc in its field; Esc puts the focus back on its "+"', async () => {
    await mount({ start: lists() })
    const plus = screen.getByRole('button', { name: 'Add to skills' })
    fireEvent.click(plus)
    fireEvent.mouseDown(document.body)
    expect(screen.queryByRole('dialog')).toBeNull()
    fireEvent.click(plus)
    fireEvent.keyDown(screen.getByRole('searchbox'), { key: 'Escape' })
    expect(screen.queryByRole('dialog')).toBeNull()
    expect(document.activeElement).toBe(plus)
  })

  it('a press outside on nothing focusable puts the focus back on the "+", not <body>', async () => {
    await mount({ start: lists() })
    const plus = screen.getByRole('button', { name: 'Add to skills' })
    fireEvent.click(plus)
    screen.getByRole('searchbox').blur()
    fireEvent.mouseDown(document.body)
    await advance()
    expect(document.activeElement).toBe(plus)
  })

  it('a right-click inside the popover does not reach the slot menu', async () => {
    await mount({ start: lists() })
    fireEvent.click(screen.getByRole('button', { name: 'Add to skills' }))
    fireEvent.contextMenu(screen.getByRole('searchbox'))
    expect(slotMenu).not.toHaveBeenCalled()
  })

  it('a read-only editor has no "+", no "⇐" and no [Relink]', async () => {
    await mount({ start: lists({ skills: [entry('team/b')] }), readOnly: true })
    expect(screen.queryAllByRole('button')).toEqual([])
  })
})

describe('[Relink] — replace a not-found item', () => {
  const relinked: LibraryRelinkOk = {
    fixed: [{ from: 'team/old/rules.md', to: 'team/new/rules.md' }],
    more: 2,
    written: [ROOT],
    skipped: [],
    stopped: null,
  }

  it('re-reads the old folder, opens "Replace <name> with…" pre-filled with the old name; a pick relinks and the drafts follow it', async () => {
    answers.set('library.relink', relinked)
    listRows = [searchRow('team/new/rules.md', 'Instruction')]
    await mount({ start: lists({ instructions: [entry('team/old/rules.md'), entry('team/z.md')] }) })
    fireEvent.click(screen.getByRole('button', { name: 'Relink team/old/rules.md' }))
    expect(calls('library.refresh')).toEqual([{ folder: 'team/old' }])
    const popover = screen.getByRole('dialog', { name: 'Replace rules.md with…' })
    expect((within(popover).getByRole('searchbox') as HTMLInputElement).value).toBe('rules')
    await advance(SEARCH_DELAY_MS)
    await advance()
    expect(calls('library.list').slice(-1)[0]).toEqual({ folder: null, query: 'rules', kinds: ['Instruction'] })
    fireEvent.click(option('rules.md'))
    await advance()
    // The mounts as read when the popover opened go with it: a mount moved since is refused.
    expect(calls('library.relink')).toEqual([{ from: 'team/old/rules.md', to: 'team/new/rules.md', root_generation: 7 }])
    expect(screen.queryByRole('dialog')).toBeNull()
    // Back on the relinked row, which outlives its [Relink].
    expect(document.activeElement).toBe(screen.getByRole('listitem', { name: 'team/old/rules.md' }))
    // ADR-0525 decision 3: every draft of the daemon follows the reply's pairs (exact) through the shell, before the line shows.
    expect(drafts.callsOf('draft_apply_map')).toEqual([
      { daemonId: 'd', mapping: [{ from: 'team/old/rules.md', to: 'team/new/rules.md', exact: true }], removed: [], written: [ROOT], trashed: [] },
    ])
    expect(screen.getByRole('status').textContent).toBe('Relinked · found and relinked 2 more')
  })

  it('a relink whose drafts could not follow says so on its result line — the relink stands', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    answers.set('library.relink', relinked)
    listRows = [searchRow('team/new/rules.md', 'Instruction')]
    await mount({ start: lists({ instructions: [entry('team/old/rules.md'), entry('team/z.md')] }) })
    drafts.refuseNext('draft_apply_map', 'invalid-argument', 'map refused')
    fireEvent.click(screen.getByRole('button', { name: 'Relink team/old/rules.md' }))
    await advance(SEARCH_DELAY_MS)
    await advance()
    fireEvent.click(option('rules.md'))
    await advance()
    expect(calls('library.relink')).toHaveLength(1)
    expect(screen.getByRole('status').textContent).toBe('Relinked · found and relinked 2 more · Unsaved drafts still name the old paths: map refused')
  })

  it('a warning line stays past RESULT_CLEAR_MS', async () => {
    answers.set('library.relink', { ...relinked, more: 0, skipped: [{ path: 'other', code: 'library-unavailable', args: {} }] })
    listRows = [searchRow('team/new/rules.md', 'Instruction')]
    await mount({ start: lists({ instructions: [entry('team/old/rules.md')] }) })
    fireEvent.click(screen.getByRole('button', { name: 'Relink team/old/rules.md' }))
    await advance(SEARCH_DELAY_MS)
    await advance()
    fireEvent.click(option('rules.md'))
    await advance()
    const line = screen.getByRole('status').textContent
    expect(line).toBe('Relinked · 1 file could not be rewritten')
    await advance(RESULT_CLEAR_MS)
    expect(screen.getByRole('status').textContent).toBe(line)
  })

  it('says what was not rewritten and where it stopped', async () => {
    answers.set('library.relink', {
      ...relinked,
      more: 0,
      skipped: [{ path: 'other', code: 'library-unavailable', args: {} }],
      stopped: { path: 'team/q.yaml', code: 'write-failed', args: {}, message: 'disk full' },
    })
    listRows = [searchRow('team/new/rules.md', 'Instruction')]
    await mount({ start: lists({ instructions: [entry('team/old/rules.md')] }) })
    fireEvent.click(screen.getByRole('button', { name: 'Relink team/old/rules.md' }))
    await advance(SEARCH_DELAY_MS)
    await advance()
    fireEvent.click(option('rules.md'))
    await advance()
    expect(screen.getByRole('status').textContent).toBe(
      'Relinked · 1 file could not be rewritten · Stopped before the end (write-failed) — relink again once that is cleared',
    )
  })

  it('a mount moved since the popover opened: the stale refusal is shown and the draft stays', async () => {
    answers.set(
      'library.relink',
      new BusCommandError({ code: 'CONFLICT', message: 'stale', args: { code: 'root-generation-stale' } }),
    )
    listRows = [searchRow('team/new/rules.md', 'Instruction')]
    await mount({ start: lists({ instructions: [entry('team/old/rules.md')] }) })
    fireEvent.click(screen.getByRole('button', { name: 'Relink team/old/rules.md' }))
    await advance(SEARCH_DELAY_MS)
    await advance()
    fireEvent.click(option('rules.md'))
    await advance()
    expect(shown.instructions.map(e => e.path)).toEqual(['team/old/rules.md'])
    expect(screen.getByRole('status').textContent).toBe(
      'Not relinked: the library folders changed since the search opened — open it again',
    )
  })

  it('when the mounts could not be read at opening, a pick sends no relink and says why', async () => {
    answers.set('library.status', new Error('link down'))
    listRows = [searchRow('team/new/rules.md', 'Instruction')]
    await mount({ start: lists({ instructions: [entry('team/old/rules.md')] }) })
    fireEvent.click(screen.getByRole('button', { name: 'Relink team/old/rules.md' }))
    await advance(SEARCH_DELAY_MS)
    await advance()
    fireEvent.click(option('rules.md'))
    await advance()
    expect(calls('library.relink')).toEqual([])
    expect(screen.getByRole('status').textContent).toBe('Not relinked: link down')
  })

  it('places the re-read of the old folder could not read are named', async () => {
    answers.set('library.refresh', {
      changed: 0,
      problems: [],
      no_kind: [],
      skipped_links: [],
      errors: [{ path: 'team/old/sub', why: 'access denied' }, { path: null, why: 'in no mount' }],
    })
    await mount({ start: lists({ instructions: [entry('team/old/rules.md')] }) })
    fireEvent.click(screen.getByRole('button', { name: 'Relink team/old/rules.md' }))
    await advance()
    expect(screen.getByText('The old folder was not fully re-read — team/old/sub: access denied; team/old: in no mount')).toBeTruthy()
  })

  it('a refused relink leaves the draft and says why', async () => {
    answers.set(
      'library.relink',
      new BusCommandError({ code: 'INVALID_ARGUMENT', message: 'kind', args: { code: 'relink-kind-mismatch' } }),
    )
    listRows = [searchRow('team/new/rules.md', 'Instruction')]
    await mount({ start: lists({ instructions: [entry('team/old/rules.md')] }) })
    fireEvent.click(screen.getByRole('button', { name: 'Relink team/old/rules.md' }))
    await advance(SEARCH_DELAY_MS)
    await advance()
    fireEvent.click(option('rules.md'))
    await advance()
    expect(shown.instructions.map(e => e.path)).toEqual(['team/old/rules.md'])
    expect(drafts.callsOf('draft_apply_map')).toEqual([])
    expect(screen.getByRole('status').textContent).toBe('Not relinked: it is of another kind')
  })

  it('a failed re-read of the old folder is said, and the search still opens', async () => {
    answers.set('library.refresh', new Error('link down'))
    await mount({ start: lists({ instructions: [entry('team/old/rules.md')] }) })
    fireEvent.click(screen.getByRole('button', { name: 'Relink team/old/rules.md' }))
    await advance()
    expect(screen.getByText('The old folder could not be re-read: link down')).toBeTruthy()
    expect(screen.getByRole('dialog', { name: 'Replace rules.md with…' })).toBeTruthy()
  })
})

describe('wired into PresetEditor', () => {
  const view = (over: Partial<PresetGetOk> = {}): PresetGetOk => ({
    path: ROOT,
    rev: 'r1',
    presets: [],
    instructions: [{ path: 'team/rules.md', line: 3 }],
    skills: [],
    hooks: [],
    settings: [],
    folders: [],
    conflicts: [],
    problems: [{ kind: 'missing', item: 'team/rules.md', via: [ROOT], code: 'not-found', args: {} }],
    notices: [],
    agents: 0,
    ...over,
  })

  it('a not-found row carries [Relink], and a section "+" pick goes into the draft (● shows)', async () => {
    __resetRegistryForTest()
    Element.prototype.scrollIntoView = vi.fn()
    answers.set('preset.get', view())
    answers.set('preset.check', { save_refuses: false, folders: [], conflicts: [], problems: [] })
    listRows = [searchRow('team/x', 'Skill')]
    await act(async () => {
      await installLibraryViewStore()
      await refreshLibraryViewStates()
    })
    render(
      <LibraryQueryProvider>
        <PresetEditor target={{ kind: 'preset', path: ROOT }} />
      </LibraryQueryProvider>,
    )
    await untilDrawn(advance)
    expect(screen.getByRole('button', { name: 'Relink rules.md' })).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Add to Skills' }))
    await search('x')
    fireEvent.click(option('x'))
    expect(within(screen.getByRole('list', { name: 'Skills' })).getByRole('listitem', { name: 'x' })).toBeTruthy()
    expect(screen.getByLabelText('Unsaved changes')).toBeTruthy()
  })

  it('Esc closes the popover and Ctrl+Z right after, without refocusing, undoes the pick', async () => {
    __resetRegistryForTest()
    Element.prototype.scrollIntoView = vi.fn()
    answers.set('preset.get', view())
    answers.set('preset.check', { save_refuses: false, folders: [], conflicts: [], problems: [] })
    listRows = [searchRow('team/x', 'Skill')]
    const dispose = installKeybindings(undefined, false)
    try {
      render(
        <LibraryQueryProvider>
          <PresetEditor target={{ kind: 'preset', path: ROOT }} />
        </LibraryQueryProvider>,
      )
      await untilDrawn(advance)
      fireEvent.click(screen.getByRole('button', { name: 'Add to Skills' }))
      await search('x')
      fireEvent.click(option('x'))
      fireEvent.keyDown(screen.getByRole('searchbox'), { key: 'Escape' })
      expect(screen.queryByRole('dialog')).toBeNull()
      expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Add to Skills' }))
      fireEvent.keyDown(document.activeElement!, { key: 'z', ctrlKey: true })
      expect(within(screen.getByRole('list', { name: 'Skills' })).queryByRole('listitem', { name: 'x' })).toBeNull()
      expect(screen.queryByLabelText('Unsaved changes')).toBeNull()
    } finally {
      dispose()
    }
  })

  async function relinkInEditor() {
    __resetRegistryForTest()
    Element.prototype.scrollIntoView = vi.fn()
    answers.set('preset.get', view({ instructions: [{ path: 'team/rules.md', line: 3 }, { path: 'team/z.md', line: 4 }] }))
    answers.set('preset.check', { save_refuses: false, folders: [], conflicts: [], problems: [] })
    answers.set('library.relink', { fixed: [{ from: 'team/rules.md', to: 'team/new.md' }], more: 0, written: [ROOT], skipped: [], stopped: null })
    listRows = [searchRow('team/new.md', 'Instruction')]
    render(
      <LibraryQueryProvider>
        <PresetEditor target={{ kind: 'preset', path: ROOT }} />
      </LibraryQueryProvider>,
    )
    await untilDrawn(advance)
    fireEvent.click(screen.getByRole('button', { name: 'Relink rules.md' }))
    await advance(SEARCH_DELAY_MS)
    await advance()
    fireEvent.click(option('new.md'))
    await advance()
    expect(screen.getByRole('status').textContent).toBe('Relinked')
  }

  it('"Relinked" goes at the next edit of the draft', async () => {
    await relinkInEditor()
    fireEvent.click(screen.getByRole('button', { name: 'Remove z.md' }))
    expect(screen.queryByText('Relinked')).toBeNull()
  })

  it('"Relinked" goes by itself after RESULT_CLEAR_MS', async () => {
    await relinkInEditor()
    await advance(RESULT_CLEAR_MS - 1)
    expect(screen.getByRole('status').textContent).toBe('Relinked')
    await advance(1)
    expect(screen.queryByText('Relinked')).toBeNull()
  })

  it('⇐, drawn, Undo, then ⇐ again with the same selection adds it again', async () => {
    __resetRegistryForTest()
    Element.prototype.scrollIntoView = vi.fn()
    answers.set('preset.get', view({ problems: [] }))
    answers.set('preset.check', { save_refuses: false, folders: [], conflicts: [], problems: [] })
    states = viewStates(1, [[2, ['team/x'], ['skill']]])
    await act(async () => {
      await installLibraryViewStore()
      await refreshLibraryViewStates()
    })
    render(
      <LibraryQueryProvider>
        <PresetEditor target={{ kind: 'preset', path: ROOT }} />
      </LibraryQueryProvider>,
    )
    await untilDrawn(advance)
    const skills = () => within(screen.getByRole('list', { name: 'Skills' })).queryAllByRole('listitem').map(r => r.getAttribute('aria-label'))
    const fromLibrary = () => screen.getByRole('button', { name: 'Add selected skill' })
    fireEvent.click(fromLibrary())
    await advance()
    expect(skills()).toEqual(['x'])
    fireEvent.click(screen.getByRole('button', { name: /^Undo/ }))
    expect(skills()).toEqual([])
    fireEvent.click(fromLibrary())
    await advance()
    expect(skills()).toEqual(['x'])
    expect(screen.queryByText(/already added/)).toBeNull()
  })

  it('an expanded preset row stays expanded under the path its relink gave it', async () => {
    __resetRegistryForTest()
    Element.prototype.scrollIntoView = vi.fn()
    answers.set(
      'preset.get',
      view({
        presets: [{ path: 'team/gone.yaml', line: 2 }],
        instructions: [],
        problems: [{ kind: 'missing', item: 'team/gone.yaml', via: [ROOT], code: 'not-found', args: {} }],
      }),
    )
    answers.set('preset.check', { save_refuses: false, folders: [], conflicts: [], problems: [] })
    answers.set('library.relink', { fixed: [{ from: 'team/gone.yaml', to: 'team/new.yaml' }], more: 0, written: [ROOT], skipped: [], stopped: null })
    listRows = [searchRow('team/new.yaml', 'Preset')]
    render(
      <LibraryQueryProvider>
        <PresetEditor target={{ kind: 'preset', path: ROOT }} />
      </LibraryQueryProvider>,
    )
    await untilDrawn(advance)
    fireEvent.click(screen.getByRole('listitem', { name: 'gone.yaml' }))
    expect(screen.getByRole('listitem', { name: 'gone.yaml' }).getAttribute('data-expanded')).toBe('true')
    fireEvent.click(screen.getByRole('button', { name: 'Relink gone.yaml' }))
    await advance(SEARCH_DELAY_MS)
    await advance()
    fireEvent.click(option('new.yaml'))
    await advance()
    expect(screen.getByRole('listitem', { name: 'new.yaml' }).getAttribute('data-expanded')).toBe('true')
  })
})

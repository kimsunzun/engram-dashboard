import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { useCallback, useRef, useState } from 'react'
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'

const daemon = vi.hoisted(() => ({
  busCommand: vi.fn(async (_name: string, _args: unknown): Promise<unknown> => ({})),
  // The re-fetch signals the library slot's triggers (`useLibraryTriggers`) hear.
  libraryChanged: new Set<() => void>(),
  connection: new Set<(state: string) => void>(),
  state: 'connected',
}))
vi.mock('../../api/clientFactory', () => ({
  agentClient: {
    busCommand: (name: string, args: unknown) => daemon.busCommand(name, args),
    get connectionState() {
      return daemon.state
    },
    onConnectionStateChange: (cb: (state: string) => void) => {
      daemon.connection.add(cb)
      return () => daemon.connection.delete(cb)
    },
    onAgentListUpdated: () => () => {},
    onProfileListUpdated: () => () => {},
    onLibraryChanged: (cb: () => void) => {
      daemon.libraryChanged.add(cb)
      return () => daemon.libraryChanged.delete(cb)
    },
  },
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

import { BusCommandError, OutcomeUnknownError } from '../../api/agentClient'
import { installFakeDraftShell, removeFakeDraftShell, type FakeDraftShell } from '../../api/testing/fakeDraftShell'
import type { LibraryListOk, LibraryRelinkOk, PresetGetOk } from '../../api/busTypes'
import type { ViewStates } from '../../../src-tauri/bindings/ViewStates'
import { fakeKeybindingsClient } from '../../api/testing/fakeKeybindingsClient'
import { installKeybindings } from '../../commands/keybindings'
import { __resetRegistryForTest } from '../../commands/registry'
import { registerKeymapCommands } from '../../keymap/coreBindings'
import { topmostOpenPopup } from '../../keymap/openPopups'
import { clearLibraryQueriesForTest, LibraryQueryProvider } from '../../slots/library/libraryQueries'
import { useLibraryTriggers } from '../../slots/library/useLibraryTriggers'
import {
  installLibraryViewStore,
  refreshLibraryViewStates,
  resetLibraryViewStoreForTest,
} from '../../slots/library/libraryViewStore'
import { RelinkButton, RESULT_CLEAR_MS, usePresetAdding } from './AddItemsPopover'
import { ANCHOR_GAP } from '../ui/floatingPlacement'
import EditorSection from './EditorSection'
import PresetEditor, { PRESET_CHECK_DELAY_MS, type SelectedRow } from './PresetEditor'
import { untilDrawn } from './testing/untilDrawn'
import { TabShownContext } from '../ui/tabShown'
import { pressButton } from '../ui/testing/pressButton'
import { applyEdit, emptyView, entryArgs, shownLists, takeEntry, type DraftEdit, type DraftLists, type EntrySection } from './presetDraft'
import { SEARCH_DELAY_MS, type SearchRow } from './SearchList'
import { answerBack } from '../../device/backLayers'

// The virtual window draws the rows that fit the scroll box's height; jsdom lays nothing out.
const clientHeight = Object.getOwnPropertyDescriptor(HTMLElement.prototype, 'clientHeight')
beforeAll(() => {
  Object.defineProperty(HTMLElement.prototype, 'clientHeight', { configurable: true, get: () => 600 })
  // The slot-visible trigger observes; jsdom has no IntersectionObserver.
  vi.stubGlobal(
    'IntersectionObserver',
    class {
      observe() {}
      disconnect() {}
    },
  )
})
afterAll(() => {
  if (clientHeight) Object.defineProperty(HTMLElement.prototype, 'clientHeight', clientHeight)
  vi.unstubAllGlobals()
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
              {adding.relink ? <RelinkButton name={e.path} open={adding.relinkOpen(section, e.path)} onOpen={anchor => adding.relink!(section, e.path, anchor)} /> : null}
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
      locked: null,
    },
    can_back: false,
    can_forward: false,
  }
}

/** One summary row: number · paths · kinds · its stamp (absent = never stamped). */
type SummaryRow = [number, string[], string[], number?]

/** `view_states`: the numbers' selections; the summary lists them in the order given (the latest selection change first). */
function viewStates(revision: number, libraries: SummaryRow[]): ViewStates {
  return {
    revision,
    libraries: libraries.map(([n, selection, kinds]) => ({ ...libraryNotice(n, selection, kinds), revision })),
    library_collapse: {},
    agent_presets: { working_folder: false, presets: false },
    selection: { revision, libraries: libraries.map(([number, paths, kinds, stamp]) => ({ number, paths, kinds, stamp: stamp ?? null })) },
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

/** The re-fetch causes a mounted library slot holds (`LibrarySlot` → `useLibraryTriggers`) — on an element of their own here. */
function SlotTriggers() {
  const ref = useRef<HTMLDivElement>(null)
  useLibraryTriggers(ref)
  return <div ref={ref} />
}

async function mount(props: Parameters<typeof Harness>[0]) {
  await act(async () => {
    await installLibraryViewStore()
    await refreshLibraryViewStates()
  })
  render(
    <LibraryQueryProvider>
      <SlotTriggers />
      <Harness {...props} />
    </LibraryQueryProvider>,
  )
  await advance()
}

/** The daemon's `library-changed` through the slot's triggers. */
async function libraryChanged() {
  await act(async () => {
    for (const cb of daemon.libraryChanged) cb()
  })
}

/** The link drops and comes back, through the slot's triggers. */
async function reconnect() {
  await act(async () => {
    for (const state of ['disconnected', 'connected']) {
      daemon.state = state
      for (const cb of daemon.connection) cb(state)
    }
  })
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
  daemon.state = 'connected'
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

/** A path's kind as the fakes read it: `.yaml` a preset, `.md` an instruction, else a skill. */
const kindOf = (path: string) => (path.endsWith('.yaml') ? 'Preset' : path.endsWith('.md') ? 'Instruction' : 'Skill')

/**
 * `preset.check`: with `candidates.paths`, one row per path — its kind from `kinds` (else by its look), blocked per `codes`; with
 * `candidates.section`, the rows of `codes`; with none, a plain draft answer.
 */
function checkAnswer(codes: Record<string, [string, unknown]> = {}, kinds: Record<string, string | null> = {}) {
  return (args: { candidates?: { section?: string | null; paths?: string[] | null } | null }) => {
    const asked = args.candidates
    const paths = asked == null ? [] : asked.section != null ? Object.keys(codes) : (asked.paths ?? [])
    const candidates = paths.map(path => ({
      path,
      kind: path in kinds ? kinds[path] : kindOf(path),
      code: codes[path]?.[0] ?? null,
      args: codes[path]?.[1] ?? null,
    }))
    return { save_refuses: false, folders: [], conflicts: [], problems: [], candidates }
  }
}

/** The candidates `preset.check` calls, in order. */
const candidateCalls = () =>
  calls('preset.check').filter(args => (args as { candidates?: unknown }).candidates != null) as {
    path: string
    skills?: unknown
    candidates: { section: string | null; paths: string[] | null }
  }[]

/** ⇐'s check rests, then its answer lands. */
async function checked() {
  await advance(PRESET_CHECK_DELAY_MS)
  await advance()
}

/** A selection summary notice: the rows in the order given (the latest selection change first). */
function selectionNotice(revision: number, rows: SummaryRow[]) {
  act(() =>
    shell.handlers.get('library-views:selection')?.({
      payload: { revision, libraries: rows.map(([number, paths, kinds, stamp]) => ({ number, paths, kinds, stamp: stamp ?? null })) },
    }),
  )
}

function deferred<T>() {
  let resolve!: (value: T) => void
  const promise = new Promise<T>(r => {
    resolve = r
  })
  return { promise, resolve }
}

describe('⇐ — add the selection of the library slot whose selection changed last (ADR-0524)', () => {
  it("takes the first row with a selection — this editor's own number too — and waits for its answer; a clean draft asks with its lists", async () => {
    const held = deferred<void>()
    const answer = checkAnswer()
    answers.set('preset.check', async (args: Parameters<typeof answer>[0]) => {
      await held.promise
      return answer(args)
    })
    states = viewStates(1, [
      [3, [], []],
      [1, ['team/a'], ['skill']],
      [2, ['team/rules.md'], ['instruction']],
    ])
    await mount({ start: lists({ skills: [entry('team/b')] }) })
    expect(candidateCalls()).toEqual([
      expect.objectContaining({ path: ROOT, skills: [{ path: 'team/b', harness: null }], candidates: { section: null, paths: ['team/a'] } }),
    ])
    expect(addSelected('skills').getAttribute('aria-disabled')).toBe('true')
    expect(addSelected('skills').title).toBe('Add selected skill')
    held.resolve()
    await advance()
    expect(addSelected('skills').getAttribute('aria-disabled')).toBeNull()
    expect(addSelected('instructions').getAttribute('aria-disabled')).toBe('true')
    expect(addSelected('instructions').title).toBe('Another kind of item')
  })

  it('is off with "Select a skill in a library slot first" when no library slot holds a selection, and asks nothing', async () => {
    answers.set('preset.check', checkAnswer())
    states = viewStates(1, [[2, [], []]])
    await mount({ start: lists() })
    await checked()
    expect(addSelected('skills').getAttribute('aria-disabled')).toBe('true')
    expect(addSelected('skills').title).toBe('Select a skill in a library slot first')
    expect(candidateCalls()).toEqual([])
  })

  it('adds what the answer lets in after the insertion point', async () => {
    answers.set('preset.check', checkAnswer())
    states = viewStates(1, [[2, ['team/x', 'team/y'], ['skill']]])
    const selected: SelectedRow = { key: 'team/b', path: 'team/b', section: 'skills', chain: [], index: 0 }
    await mount({ start: lists({ skills: [entry('team/b'), entry('team/c')] }), selected })
    await checked()
    fireEvent.click(addSelected('skills'))
    expect(shown.skills.map(e => e.path)).toEqual(['team/b', 'team/x', 'team/y', 'team/c'])
    expect(screen.queryByRole('status')).toBeNull()
  })

  it("fits by the answer's kinds — a revealed selection (no kinds) too; a partial press names each skip", async () => {
    answers.set('preset.check', checkAnswer({ 'team/dup': ['skill-name-conflict', { name: 'dup' }] }, { 'team/gone': null }))
    states = viewStates(1, [[2, ['team/x', 'team/rules.md', 'team/have', 'team/gone', 'team/dup'], []]])
    await mount({ start: lists({ skills: [entry('team/have')] }) })
    await checked()
    fireEvent.click(addSelected('skills'))
    expect(shown.skills.map(e => e.path)).toEqual(['team/have', 'team/x'])
    expect(screen.getByRole('status').textContent).toBe(
      '1 added · 1 could not be added (name conflict) · 1 could not be added (another kind) · 1 not in the library · 1 already added',
    )
  })

  it('dims as the edited preset itself when its own list selects it, and with the daemon\'s reasons when nothing can go in', async () => {
    answers.set(
      'preset.check',
      checkAnswer({ [ROOT]: ['preset-cycle', { path: ROOT }], 'team/q.yaml': ['preset-cycle', { path: ROOT }], 'team/r.yaml': ['skill-name-conflict', { name: 's' }] }),
    )
    states = viewStates(1, [[1, [ROOT], ['preset']]])
    await mount({ start: lists() })
    await checked()
    expect(addSelected('presets').getAttribute('aria-disabled')).toBe('true')
    expect(addSelected('presets').title).toBe('A preset cannot include itself')
    selectionNotice(5, [[2, ['team/q.yaml', 'team/r.yaml'], ['preset']]])
    // A new source: the old answer does not count — off with its usual words until the new one lands.
    expect(addSelected('presets').title).toBe('Add selected preset')
    await checked()
    expect(addSelected('presets').getAttribute('aria-disabled')).toBe('true')
    expect(addSelected('presets').title).toBe('Would create a cycle · Conflicts with s')
  })

  it('a failed check turns ⇐ off with why', async () => {
    answers.set('preset.check', new BusCommandError({ code: 'CONFLICT', message: 'mount', args: { code: 'library-unavailable' } }))
    states = viewStates(1, [[2, ['team/x'], ['skill']]])
    await mount({ start: lists() })
    await checked()
    expect(addSelected('skills').getAttribute('aria-disabled')).toBe('true')
    expect(addSelected('skills').title).toBe('The selection could not be checked: its library folder cannot be read')
  })

  it("an older source's answer landing late is ignored", async () => {
    const first = deferred<void>()
    const answer = checkAnswer({ 'team/x': ['skill-name-conflict', { name: 'x' }] })
    answers.set('preset.check', async (args: Parameters<typeof answer>[0]) => {
      if (args.candidates?.paths?.[0] === 'team/x') await first.promise
      return answer(args)
    })
    states = viewStates(1, [[2, ['team/x'], ['skill']]])
    await mount({ start: lists() })
    await checked()
    selectionNotice(5, [[2, ['team/y'], ['skill']]])
    await checked()
    expect(addSelected('skills').getAttribute('aria-disabled')).toBeNull()
    first.resolve()
    await advance()
    expect(addSelected('skills').getAttribute('aria-disabled')).toBeNull()
    expect(addSelected('skills').title).toBe('Add selected skill')
  })

  // Driven through the re-fetch triggers a mounted library slot holds; the replacement answer is held, so the old one must be gone.
  it.each([
    ['a library change', libraryChanged],
    ['a reconnect', reconnect],
  ])('%s drops the answer until the new one lands', async (_name, signal) => {
    const again = deferred<void>()
    const answer = checkAnswer({ 'team/x': ['skill-name-conflict', { name: 'x' }] })
    answers.set('preset.check', async (args: Parameters<typeof answer>[0]) => {
      if (candidateCalls().length > 1) await again.promise
      return answer(args)
    })
    states = viewStates(1, [[2, ['team/x'], ['skill']]])
    await mount({ start: lists() })
    await checked()
    expect(addSelected('skills').title).toBe('Conflicts with x')
    await signal()
    await advance()
    expect(candidateCalls()).toHaveLength(2)
    expect(addSelected('skills').getAttribute('aria-disabled')).toBe('true')
    expect(addSelected('skills').title).toBe('Add selected skill')
    again.resolve()
    await advance()
    expect(addSelected('skills').title).toBe('Conflicts with x')
  })

  // A new source is a new check, the same paths included (its number and stamp are the key): until its answer, ⇐ is off with its
  //   usual words — neither the old answer nor the old failure carries over through the debounce.
  // Another number, or the same number with a new stamp (its selection changed and came back between two checks).
  it.each([
    ['another number', [3, ['team/x'], ['skill'], 5] as SummaryRow],
    ['the same number with a new stamp', [2, ['team/x'], ['skill'], 5] as SummaryRow],
  ])('a new source with the same paths (%s) waits for its own answer and does not inherit a failed one', async (_name, next) => {
    let fail = true
    const answer = checkAnswer()
    answers.set('preset.check', async (args: Parameters<typeof answer>[0]) => {
      if (fail) throw new BusCommandError({ code: 'CONFLICT', message: 'mount', args: { code: 'library-unavailable' } })
      return answer(args)
    })
    states = viewStates(1, [[2, ['team/x'], ['skill'], 4]])
    await mount({ start: lists() })
    await checked()
    expect(addSelected('skills').title).toBe('The selection could not be checked: its library folder cannot be read')
    fail = false
    selectionNotice(5, next[0] === 2 ? [next] : [next, [2, ['team/x'], ['skill'], 4]])
    expect(addSelected('skills').getAttribute('aria-disabled')).toBe('true')
    expect(addSelected('skills').title).toBe('Add selected skill')
    await checked()
    expect(candidateCalls()).toHaveLength(2)
    expect(addSelected('skills').getAttribute('aria-disabled')).toBeNull()
  })

  it("after the old source's answer settled, a new source keeps ⇐ off through the debounce — its paths cannot go in early", async () => {
    answers.set('preset.check', checkAnswer())
    states = viewStates(1, [[2, ['team/x'], ['skill'], 4]])
    await mount({ start: lists() })
    await checked()
    expect(addSelected('skills').getAttribute('aria-disabled')).toBeNull()
    selectionNotice(5, [[3, ['team/x'], ['skill'], 5]])
    await advance(PRESET_CHECK_DELAY_MS - 1)
    expect(candidateCalls()).toHaveLength(1)
    expect(addSelected('skills').getAttribute('aria-disabled')).toBe('true')
    fireEvent.click(addSelected('skills'))
    expect(shown.skills).toEqual([])
    await advance(1)
    await advance()
    expect(candidateCalls()).toHaveLength(2)
    expect(addSelected('skills').getAttribute('aria-disabled')).toBeNull()
  })

  it('once its add is drawn, ⇐ is off as already added', async () => {
    answers.set('preset.check', checkAnswer())
    states = viewStates(1, [[2, ['team/x'], ['skill']]])
    await mount({ start: lists() })
    await checked()
    fireEvent.click(addSelected('skills'))
    expect(shown.skills.map(e => e.path)).toEqual(['team/x'])
    expect(addSelected('skills').getAttribute('aria-disabled')).toBe('true')
    expect(addSelected('skills').title).toBe('Already added')
  })
})

describe('"+" — the daemon\'s dims (ADR-0524 d5)', () => {
  it('one check per opening dims "Would create a cycle" and "Conflicts with <name>"; a pick re-judges only "already added"', async () => {
    answers.set('preset.check', checkAnswer({ 'team/q.yaml': ['preset-cycle', { path: ROOT }], 'team/r.yaml': ['skill-name-conflict', { name: 's' }] }))
    listRows = [searchRow('team/q.yaml', 'Preset'), searchRow('team/r.yaml', 'Preset'), searchRow('team/t.yaml', 'Preset')]
    await mount({ start: lists() })
    fireEvent.click(screen.getByRole('button', { name: 'Add to presets' }))
    await search('yaml')
    expect(candidateCalls().filter(args => args.candidates.section === 'presets')).toHaveLength(1)
    expect(option('q.yaml').textContent).toContain('Would create a cycle')
    expect(option('r.yaml').textContent).toContain('Conflicts with s')
    fireEvent.click(option('q.yaml'))
    fireEvent.click(option('t.yaml'))
    expect(shown.presets.map(e => e.path)).toEqual(['team/t.yaml'])
    expect(option('t.yaml').textContent).toContain('Already added')
    expect(candidateCalls().filter(args => args.candidates.section === 'presets')).toHaveLength(1)
  })

  it('until its answer only what the popover knows dims; a library change while it is open asks again', async () => {
    const held = deferred<void>()
    const answer = checkAnswer({ 'team/q.yaml': ['preset-cycle', { path: ROOT }] })
    answers.set('preset.check', async (args: Parameters<typeof answer>[0]) => {
      await held.promise
      return answer(args)
    })
    listRows = [searchRow('team/q.yaml', 'Preset')]
    await mount({ start: lists() })
    fireEvent.click(screen.getByRole('button', { name: 'Add to presets' }))
    await search('yaml')
    expect(option('q.yaml').getAttribute('aria-disabled')).not.toBe('true')
    held.resolve()
    await advance()
    expect(option('q.yaml').textContent).toContain('Would create a cycle')
    // Driven through the slot's triggers; the new answer is held, so the old dims must be gone meanwhile.
    const again = deferred<void>()
    answers.set('preset.check', async (args: Parameters<typeof answer>[0]) => {
      await again.promise
      return answer(args)
    })
    await libraryChanged()
    await advance()
    expect(candidateCalls().filter(args => args.candidates.section === 'presets')).toHaveLength(2)
    expect(option('q.yaml').textContent).not.toContain('Would create a cycle')
    again.resolve()
    await advance()
    expect(option('q.yaml').textContent).toContain('Would create a cycle')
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

  it('opens under its "+", not under the section title at the other end of the head', async () => {
    const rects = vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
      if (this.getAttribute('aria-label') === 'Add to skills') return new DOMRect(500, 100, 24, 24)
      if (this.getAttribute('role') === 'dialog') return new DOMRect(0, 0, 360, 200)
      return new DOMRect(0, 0, 0, 0)
    })
    try {
      await mount({ start: lists() })
      fireEvent.click(screen.getByRole('button', { name: 'Add to skills' }))
      const { left, top } = screen.getByRole('dialog', { name: 'Search skills' }).style
      expect([left, top]).toEqual(['500px', `${124 + ANCHOR_GAP}px`])
    } finally {
      rects.mockRestore()
    }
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

  it('Back closes it and puts the focus back on the "+"', async () => {
    await mount({ start: lists() })
    const plus = screen.getByRole('button', { name: 'Add to skills' })
    fireEvent.click(plus)
    act(() => void answerBack())
    expect(screen.queryByRole('dialog')).toBeNull()
    expect(document.activeElement).toBe(plus)
  })

  describe('as an open popup (ADR-0530 decision 1)', () => {
    let dispose: (() => void) | null = null
    beforeEach(() => {
      __resetRegistryForTest()
      registerKeymapCommands()
      dispose = installKeybindings(fakeKeybindingsClient().client)
    })
    afterEach(() => {
      dispose?.()
      dispose = null
    })
    const esc = () => fireEvent.keyDown(document.activeElement!, { key: 'Escape' })
    const start = () => lists({ skills: [entry('team/gone')] })
    async function open(name: string) {
      await mount({ start: start() })
      fireEvent.click(screen.getByRole('button', { name }))
      await advance()
      expect(document.activeElement).toBe(screen.getByRole('searchbox'))
    }

    it.each(['Add to skills', 'Relink team/gone'])('"%s": it closes when the focus goes elsewhere, and leaves it there', async name => {
      await open(name)
      const elsewhere = screen.getByRole('button', { name: 'Add to presets' })
      act(() => elsewhere.focus())
      await advance()
      expect(screen.queryByRole('dialog')).toBeNull()
      expect(document.activeElement).toBe(elsewhere)
      expect(topmostOpenPopup()).toBeUndefined()
    })

    it.each([
      ['Add to skills', () => screen.getByRole('button', { name: 'Add to skills' })],
      ['Relink team/gone', () => screen.getByRole('listitem', { name: 'team/gone' })],
    ])('"%s": Esc closes it with the focus on the body, and the focus goes back to where it came from', async (name, back) => {
      await open(name)
      act(() => screen.getByRole('searchbox').blur())
      expect(document.activeElement).toBe(document.body)
      esc()
      expect(screen.queryByRole('dialog')).toBeNull()
      expect(document.activeElement).toBe(back())
    })

    it('Esc unbound leaves it open', async () => {
      dispose?.()
      dispose = installKeybindings(
        fakeKeybindingsClient({ rev: 1, file: 'ok', bindings: [{ key: 'escape', command: null, area: 'popup' }] }).client,
      )
      await open('Add to skills')
      esc()
      expect(screen.queryByRole('dialog')).not.toBeNull()
    })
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

  it.each(['Add to skills', 'Relink team/gone'])('"%s": it closes when its tab stops being shown, and moves no focus into that tab', async name => {
    const inTab = (tabShown: boolean) => (
      <TabShownContext value={tabShown}>
        <LibraryQueryProvider>
          <Harness start={lists({ skills: [entry('team/gone')] })} />
        </LibraryQueryProvider>
      </TabShownContext>
    )
    const view = render(inTab(true))
    await advance()
    fireEvent.click(screen.getByRole('button', { name }))
    await advance()
    expect(document.activeElement).toBe(screen.getByRole('searchbox'))
    view.rerender(inTab(false))
    await advance()
    // `hidden`: closed, not merely undrawn with its tab.
    expect(screen.queryByRole('dialog', { hidden: true })).toBeNull()
    expect(view.container.contains(document.activeElement)).toBe(false)
  })

  it.each(['Add to skills', 'Relink team/gone'])('"%s": a second press closes it, the next one opens it, and only this button says it is open', async name => {
    await mount({ start: lists({ skills: [entry('team/gone')] }) })
    const button = screen.getByRole('button', { name })
    const popup = () => screen.queryByRole('dialog')
    const open = () => screen.getAllByRole('button').filter(b => b.getAttribute('aria-expanded') === 'true')
    expect([button.getAttribute('aria-haspopup'), button.getAttribute('aria-expanded')]).toEqual(['dialog', 'false'])
    pressButton(button)
    expect(popup()).not.toBeNull()
    expect(open()).toEqual([button])
    pressButton(button)
    expect(popup()).toBeNull()
    expect(open()).toEqual([])
    pressButton(button)
    expect(popup()).not.toBeNull()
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

  it('a relink that got no answer says it may have been made; one never sent, its mounts unread, says "Not relinked"', async () => {
    const relink = async () => {
      await mount({ start: lists({ instructions: [entry('team/old/rules.md')] }) })
      fireEvent.click(screen.getByRole('button', { name: 'Relink team/old/rules.md' }))
      await advance(SEARCH_DELAY_MS)
      await advance()
      fireEvent.click(option('rules.md'))
      await advance()
      return screen.getByRole('status').textContent
    }
    listRows = [searchRow('team/new/rules.md', 'Instruction')]
    answers.set('library.relink', new OutcomeUnknownError('connection lost'))
    expect(await relink()).toBe('Engram did not answer in time. The change may or may not have been made — check the list.')
    cleanup()
    answers.set('library.status', new OutcomeUnknownError('connection lost'))
    expect(await relink()).toBe('Not relinked: connection lost')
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
    registerKeymapCommands()
    Element.prototype.scrollIntoView = vi.fn()
    answers.set('preset.get', view())
    answers.set('preset.check', { save_refuses: false, folders: [], conflicts: [], problems: [] })
    listRows = [searchRow('team/x', 'Skill')]
    const dispose = installKeybindings()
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
    answers.set('preset.check', checkAnswer())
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
    await checked()
    fireEvent.click(fromLibrary())
    await advance()
    expect(skills()).toEqual(['x'])
    fireEvent.click(screen.getByRole('button', { name: /^Undo/ }))
    expect(skills()).toEqual([])
    await checked()
    fireEvent.click(fromLibrary())
    await advance()
    expect(skills()).toEqual(['x'])
    expect(screen.queryByText(/already added/)).toBeNull()
  })

  // ADR-0524 d1 – d3 · ui-rules R12: the lock sits before the name; the icon is its only cue.
  it('a library slot\'s lock: before the name, pressed state and tooltip, a press toggles, a refused one says why; none without a lock', async () => {
    __resetRegistryForTest()
    Element.prototype.scrollIntoView = vi.fn()
    answers.set('preset.get', view({ problems: [] }))
    answers.set('preset.check', checkAnswer())
    const toggle = vi.fn(async () => {
      throw new BusCommandError({ code: 'INVALID_ARGUMENT', message: 'none', args: { code: 'nothing-to-lock' } })
    })
    const { rerender } = render(
      <LibraryQueryProvider>
        <PresetEditor target={{ kind: 'preset', path: ROOT }} lock={{ locked: true, toggle, release: vi.fn() }} />
      </LibraryQueryProvider>,
    )
    await untilDrawn(advance)
    const lock = screen.getByRole('button', { name: 'Keep this preset in the editor' })
    expect(lock.getAttribute('aria-pressed')).toBe('true')
    expect(lock.title).toBe('Keep this preset in the editor')
    expect(lock.nextElementSibling?.tagName).toBe('H2')
    fireEvent.click(lock)
    await advance()
    expect(toggle).toHaveBeenCalledTimes(1)
    expect(screen.getByRole('alert').textContent).toBe('The lock did not change: refused (nothing-to-lock)')
    rerender(
      <LibraryQueryProvider>
        <PresetEditor target={{ kind: 'preset', path: ROOT }} />
      </LibraryQueryProvider>,
    )
    expect(screen.queryByRole('button', { name: 'Keep this preset in the editor' })).toBeNull()
  })

  it('a locked preset whose read answers NOT_FOUND sends the guarded unlock for that path; an unlocked one sends none', async () => {
    __resetRegistryForTest()
    Element.prototype.scrollIntoView = vi.fn()
    answers.set('preset.get', new BusCommandError({ code: 'NOT_FOUND', message: 'gone', args: { code: 'not-found' } }))
    const release = vi.fn(async (_path: string) => {})
    render(
      <LibraryQueryProvider>
        <PresetEditor target={{ kind: 'preset', path: ROOT }} lock={{ locked: false, toggle: vi.fn(), release }} />
      </LibraryQueryProvider>,
    )
    await advance()
    await advance()
    expect(release).not.toHaveBeenCalled()
    cleanup()
    clearLibraryQueriesForTest()
    render(
      <LibraryQueryProvider>
        <PresetEditor target={{ kind: 'preset', path: ROOT }} lock={{ locked: true, toggle: vi.fn(), release }} />
      </LibraryQueryProvider>,
    )
    await advance()
    await advance()
    expect(release).toHaveBeenCalledWith(ROOT)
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

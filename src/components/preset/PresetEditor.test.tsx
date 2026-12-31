import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const daemon = vi.hoisted(() => ({
  busCommand: vi.fn(async (_name: string, _args: unknown): Promise<unknown> => ({})),
  answers: new Map<string, unknown>(),
}))
vi.mock('../../api/clientFactory', () => ({
  agentClient: { busCommand: (name: string, args: unknown) => daemon.busCommand(name, args) },
}))

import { BusCommandError } from '../../api/agentClient'
import { installFakeDraftShell, removeFakeDraftShell, type FakeDraftShell } from '../../api/testing/fakeDraftShell'
import { fakeKeybindingsClient, keybindingsSnapshot } from '../../api/testing/fakeKeybindingsClient'
import type { PresetGetOk, ProblemRow } from '../../api/busTypes'
import { installKeybindings } from '../../commands/keybindings'
import { __resetRegistryForTest, CommandFailure, register } from '../../commands/registry'
import { clearLibraryQueriesForTest, invalidateLibrary, LibraryQueryProvider } from '../../slots/library/libraryQueries'
import { classSpecificity, selectionFills } from '../../styles/testing/selectionFills'
import editorRowCss from './editorRow.css?raw'
import editorRowSource from './EditorRow.tsx?raw'
import PresetEditor, { PRESET_CHECK_DELAY_MS, ROW_FLASH_MS, validSelection, type PresetEditorProps } from './PresetEditor'
import { untilDrawn } from './testing/untilDrawn'

const ROOT = 'team/p.yaml'

function preset(path: string, over: Partial<PresetGetOk> = {}): PresetGetOk {
  return {
    path,
    rev: 'r1',
    presets: [],
    instructions: [],
    skills: [],
    hooks: [],
    settings: [],
    folders: [],
    conflicts: [],
    problems: [],
    notices: [],
    agents: 0,
    ...over,
  }
}

const ROOT_VIEW = preset(ROOT, {
  presets: [{ path: 'team/inner.yaml', line: 2 }],
  instructions: [{ path: 'team/rules.md', line: 3 }],
  skills: [
    { path: 'team/zeta', harness: 'codex', line: 4 },
    { path: 'team/alpha', line: 5 },
  ],
  hooks: [{ path: 'team/hooky', line: 6 }],
  settings: [{ path: 'team/s.yaml', line: 7 }],
  folders: [{ path: 'D:/docs', line: 8, status: 'ok' }],
  agents: 2,
})

const INNER_VIEW = preset('team/inner.yaml', {
  presets: [{ path: 'team/deep.yaml', line: 2 }],
  instructions: [{ path: 'team/x.md', line: 3 }],
})

const missingInInner: ProblemRow = {
  kind: 'missing',
  item: 'team/x.md',
  via: [ROOT, 'team/inner.yaml'],
  code: 'not-found',
  args: {},
}

/** Answers by `name path`, else by `name`; a function answer gets the args, an Error answer is thrown. */
function answer(key: string, value: unknown) {
  daemon.answers.set(key, value)
}

/** `preset.save`'s answer: the preset as committed — the draft's lists as rows. */
function savedAs(args: { path: string; folders?: string[] } & Record<string, { path: string; backend?: string | null }[] | undefined>) {
  const rows = (list: { path: string; backend?: string | null }[]) => list.map((e, i) => ({ ...e, line: i + 1 }))
  // Left out = the file's own list stays (ADR-0523).
  return preset(args.path, {
    presets: args.presets ? rows(args.presets) : ROOT_VIEW.presets,
    instructions: args.instructions ? rows(args.instructions) : ROOT_VIEW.instructions,
    skills: args.skills ? rows(args.skills) : ROOT_VIEW.skills,
    hooks: args.hooks ? rows(args.hooks) : ROOT_VIEW.hooks,
    settings: args.settings ? rows(args.settings) : ROOT_VIEW.settings,
    folders: args.folders ? args.folders.map((path, i) => ({ path, line: i + 1, status: 'ok' })) : ROOT_VIEW.folders,
  })
}

const calls = (name: string) => daemon.busCommand.mock.calls.filter(([n]) => n === name)

/** Runs every timer and promise due within `ms` of virtual time, inside act. */
async function advance(ms = 0) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms)
  })
}

async function mount(props: Partial<PresetEditorProps> = {}) {
  const rendered = render(
    <LibraryQueryProvider>
      <PresetEditor target={{ kind: 'preset', path: ROOT }} {...props} />
    </LibraryQueryProvider>,
  )
  await untilDrawn(advance)
  return rendered
}

let shell: FakeDraftShell

const row = (name: string) => screen.getByRole('listitem', { name })
const unsaved = () => screen.queryByLabelText('Unsaved changes')
const saveButton = () => screen.getByRole('button', { name: 'Save' }) as HTMLButtonElement

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
  shell = installFakeDraftShell()
  // ADR-0525: the shell saves — the fake sends the lists that differ from the baseline as the daemon's preset.save.
  shell.save = async (path, fields) => ((await daemon.busCommand('preset.save', { path, ...fields })) as { rev?: string }).rev ?? 'saved'
  __resetRegistryForTest()
  Element.prototype.scrollIntoView = vi.fn()
  daemon.answers.clear()
  answer(`preset.get ${ROOT}`, ROOT_VIEW)
  answer('preset.get team/inner.yaml', INNER_VIEW)
  answer('preset.check', { save_refuses: false, folders: [], conflicts: [], problems: [] })
  answer('preset.save', savedAs)
  answer('library.status', { daemon_id: 'd', mounts: [], config: '', suggested_new: '', root_generation: 7 })
  daemon.busCommand.mockReset()
  daemon.busCommand.mockImplementation(async (name, args) => {
    const path = (args as { path?: string }).path
    const value = daemon.answers.has(`${name} ${path}`) ? daemon.answers.get(`${name} ${path}`) : daemon.answers.get(name)
    if (value === undefined) throw new Error(`unexpected ${name} ${path}`)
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

describe('PresetEditor — the head and the sections drawn from preset.get', () => {
  it('shows the name, "Used by N agents", the six sections in order, skills by name, a tag chip and the folder path', async () => {
    await mount()
    const editor = screen.getByRole('region', { name: 'Preset p' })
    expect(within(editor).getByRole('heading', { level: 2 }).textContent).toBe('p')
    expect(screen.getByText('Used by 2 agents')).toBeTruthy()
    expect([...editor.querySelectorAll('[data-editor-section]')].map(s => s.getAttribute('data-editor-section'))).toEqual([
      'presets',
      'instructions',
      'skills',
      'hooks',
      'settings',
      'folders',
    ])
    const skills = within(screen.getByRole('list', { name: 'Skills' })).getAllByRole('listitem')
    expect(skills.map(s => s.getAttribute('aria-label'))).toEqual(['alpha', 'zeta'])
    expect(skills[1].textContent).toContain('codex')
    expect(row('D:\\docs')).toBeTruthy()
    expect(unsaved()).toBeNull()
    expect(saveButton().getAttribute('aria-disabled')).toBe('true')
  })

  it('the box around the sections says that its bar hides (ADR-0602)', async () => {
    await mount()
    expect(document.querySelector('[data-editor-section]')!.closest('.overflow-auto')!.classList.contains('engram-scrollbar-hides')).toBe(true)
  })

  it('Graph sits at the head\'s right end before undo and shows the preset in the reference graph; its failure stays until the next edit', async () => {
    const graphShow = vi.fn(async (_args: unknown) => {
      throw new CommandFailure('NOT_FOUND', 'no node')
    })
    register({ id: 'referenceGraph.show', title: () => 'show', category: 'referenceGraph', run: args => graphShow(args) })
    await mount()
    const graph = screen.getByRole('button', { name: /Graph/ })
    const undo = screen.getByRole('button', { name: /^Undo/ })
    expect(graph.compareDocumentPosition(undo) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    fireEvent.click(graph)
    await advance()
    expect(graphShow.mock.calls).toEqual([[{ item: ROOT }]])
    expect(screen.getByRole('alert').textContent).toBe('Not in the reference graph')
    fireEvent.click(within(row('rules.md')).getByRole('button', { name: 'Remove rules.md' }))
    expect(screen.queryByText('Not in the reference graph')).toBeNull()
  })

  it('the head row that holds the name and Graph · undo · redo · Save is set to wrap', async () => {
    // jsdom lays nothing out: this pins the wrap on the row that holds both the name and the buttons; the narrow pane itself is a live check.
    await mount()
    const name = within(screen.getByRole('region', { name: 'Preset p' })).getByRole('heading', { level: 2 })
    const head = name.parentElement!
    expect(head.contains(screen.getByRole('button', { name: /Graph/ }))).toBe(true)
    expect(head.contains(saveButton())).toBe(true)
    expect(head.className.split(' ')).toContain('flex-wrap')
  })

  it('a read-only preset keeps Graph, with no undo, redo or Save', async () => {
    await mount({ readOnly: true })
    expect(screen.getByRole('button', { name: /Graph/ })).toBeTruthy()
    expect(screen.queryByRole('button', { name: /^Undo/ })).toBeNull()
    expect(screen.queryByRole('button', { name: 'Save' })).toBeNull()
  })

  it('carries the preset editor focus scope on its root', async () => {
    await mount()
    expect(screen.getByRole('region', { name: 'Preset p' }).getAttribute('data-focus-scope')).toBe('preset-editor')
  })
})

// ADR-0524 d3: the lock lets go of a preset that is gone — by the path read, every NOT_FOUND read; a failure shows and goes again.
describe('PresetEditor — the lock', () => {
  it('a locked preset that reads NOT_FOUND sends the guarded release; a failed one shows on its line and goes again on the next read', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    answer(`preset.get ${ROOT}`, new BusCommandError({ code: 'NOT_FOUND', message: 'gone', args: { code: 'not-found' } }))
    const release = vi.fn(async (_path: string): Promise<void> => {
      throw new Error('link lost')
    })
    await mount({ lock: { locked: true, toggle: async () => {}, release } })
    expect(release.mock.calls).toEqual([[ROOT]])
    expect(screen.getByText('This preset is gone, but its lock could not be released: link lost')).toBeTruthy()
    release.mockImplementation(async () => {})
    await act(async () => {
      void invalidateLibrary()
    })
    await advance()
    expect(release.mock.calls).toEqual([[ROOT], [ROOT]])
    expect(screen.queryByText(/its lock could not be released/)).toBeNull()
  })

  it("an older release's late failure does not bring the warning back after a newer one went through", async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    answer(`preset.get ${ROOT}`, new BusCommandError({ code: 'NOT_FOUND', message: 'gone', args: { code: 'not-found' } }))
    let failFirst!: (e: Error) => void
    const release = vi.fn(
      (_path: string): Promise<void> =>
        new Promise((_resolve, reject) => {
          failFirst = reject
        }),
    )
    await mount({ lock: { locked: true, toggle: async () => {}, release } })
    expect(release).toHaveBeenCalledTimes(1)
    const first = failFirst
    release.mockImplementation(async () => {})
    await act(async () => {
      void invalidateLibrary()
    })
    await advance()
    expect(release).toHaveBeenCalledTimes(2)
    await act(async () => {
      first(new Error('link lost'))
    })
    await advance()
    expect(screen.queryByText(/its lock could not be released/)).toBeNull()
  })

  it('the warning goes when the preset reads again', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    answer(`preset.get ${ROOT}`, new BusCommandError({ code: 'NOT_FOUND', message: 'gone', args: { code: 'not-found' } }))
    const release = vi.fn(async (_path: string): Promise<void> => {
      throw new Error('link lost')
    })
    await mount({ lock: { locked: true, toggle: async () => {}, release } })
    expect(screen.getByText('This preset is gone, but its lock could not be released: link lost')).toBeTruthy()
    answer(`preset.get ${ROOT}`, ROOT_VIEW)
    await act(async () => {
      void invalidateLibrary()
    })
    await untilDrawn(advance)
    expect(screen.queryByText(/its lock could not be released/)).toBeNull()
    expect(release).toHaveBeenCalledTimes(1)
  })
})

describe('PresetEditor — edits, undo / redo and [Save]', () => {
  it('× removes a row into the draft: ● shows and Save lights; ↶ brings it back and clears ●; ↷ removes it again', async () => {
    await mount()
    fireEvent.click(screen.getByRole('button', { name: 'Remove rules.md' }))
    expect(screen.queryByRole('listitem', { name: 'rules.md' })).toBeNull()
    expect(unsaved()).not.toBeNull()
    expect(saveButton().getAttribute('aria-disabled')).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: 'Undo (Ctrl+Z)' }))
    expect(row('rules.md')).toBeTruthy()
    expect(unsaved()).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: 'Redo (Ctrl+Shift+Z)' }))
    expect(screen.queryByRole('listitem', { name: 'rules.md' })).toBeNull()
    expect(calls('preset.save')).toEqual([])
  })

  it('Save asks the shell, which saves only the list that changed; the ● clears, and an undo past the save brings it back', async () => {
    await mount()
    fireEvent.click(screen.getByRole('button', { name: 'Remove alpha' }))
    fireEvent.click(saveButton())
    await advance()
    expect(shell.callsOf('draft_save')).toEqual([{ daemonId: 'd', path: ROOT }])
    expect(calls('preset.save')).toEqual([
      [
        'preset.save',
        // ADR-0523: only the list that changed; ADR-0525 decision 2: no root generation.
        { path: ROOT, skills: [{ path: 'team/zeta', harness: 'codex' }] },
      ],
    ])
    expect(unsaved()).toBeNull()
    expect(screen.queryByRole('listitem', { name: 'alpha' })).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: 'Undo (Ctrl+Z)' }))
    expect(row('alpha')).toBeTruthy()
    expect(unsaved()).not.toBeNull()
  })

  it('an edit made while the save is out stays unsaved after the reply', async () => {
    let reply: (v: unknown) => void = () => {}
    answer('preset.save', () => new Promise(resolve => (reply = resolve)))
    await mount()
    fireEvent.click(screen.getByRole('button', { name: 'Remove alpha' }))
    fireEvent.click(saveButton())
    expect(screen.getByRole('status').textContent).toBe('Saving…')
    await advance()
    fireEvent.click(screen.getByRole('button', { name: 'Remove rules.md' }))
    await act(async () => reply(preset(ROOT, { skills: [{ path: 'team/zeta', harness: 'codex', line: 4 }] })))
    await advance()
    expect(unsaved()).not.toBeNull()
    expect(screen.queryByRole('listitem', { name: 'rules.md' })).toBeNull()
  })

  it('a save with no answer keeps the draft and says it may not have completed; a refusal says why', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    answer('preset.save', new Error('connection lost'))
    await mount()
    fireEvent.click(screen.getByRole('button', { name: 'Remove alpha' }))
    fireEvent.click(saveButton())
    await advance()
    expect(screen.getByRole('alert').textContent).toBe('Last save failed: the save may not have completed — save again to be sure')
    expect(unsaved()).not.toBeNull()
    answer('preset.save', new BusCommandError({ code: 'NOT_FOUND', message: 'gone', args: { code: 'not-found' } }))
    fireEvent.click(saveButton())
    await advance()
    expect(screen.getByRole('alert').textContent).toBe('Last save failed: the preset is no longer there (moved, renamed or deleted)')
    expect(unsaved()).not.toBeNull()
  })

  // T-286 (3), ADR-0535
  it('the Undo, Redo and Save tooltips show the keys that run them in the editor, and follow a rebind', async () => {
    const keys = fakeKeybindingsClient(null)
    await mount({ keybindings: keys.client })
    const titles = () =>
      [/^Undo/, /^Redo/].map(name => screen.getByRole('button', { name }).title).concat(saveButton().title)
    expect(titles()).toEqual(['Undo (Ctrl+Z)', 'Redo (Ctrl+Shift+Z)', 'Save (Ctrl+S)'])
    act(() =>
      keys.set(
        keybindingsSnapshot(1, [
          { key: 'ctrl+u', area: 'presetEditor', command: 'presetEditor.undo' },
          { key: 'ctrl+shift+z', area: 'presetEditor', command: null },
          { key: 'ctrl+y', area: 'presetEditor', command: null },
          { key: 'ctrl+s', area: 'presetEditor', command: 'presetEditor.undo' },
        ]),
      ),
    )
    expect(titles()).toEqual(['Undo (Ctrl+S)', 'Redo', 'Save'])
  })

  it('Ctrl+Z, Ctrl+Y and Ctrl+S reach the editor holding the focus through the key table', async () => {
    const dispose = installKeybindings()
    try {
      await mount()
      fireEvent.click(screen.getByRole('button', { name: 'Remove alpha' }))
      row('rules.md').focus()
      fireEvent.keyDown(document.activeElement!, { key: 'z', ctrlKey: true })
      await advance()
      expect(row('alpha')).toBeTruthy()
      fireEvent.keyDown(document.activeElement!, { key: 'y', ctrlKey: true })
      await advance()
      expect(screen.queryByRole('listitem', { name: 'alpha' })).toBeNull()
      fireEvent.keyDown(document.activeElement!, { key: 's', ctrlKey: true })
      await advance()
      expect(calls('preset.save')).toHaveLength(1)
      expect(unsaved()).toBeNull()
    } finally {
      dispose()
    }
  })
})

describe('PresetEditor — read-only (a built-in preset)', () => {
  it('has no ×, no ↶ ↷ Save and never sends preset.check; its problems come from preset.get', async () => {
    answer('preset.get built-in/presets/default.yaml', preset('built-in/presets/default.yaml', {
      instructions: [{ path: 'built-in/instructions/priming.md', line: 1 }],
      problems: [{ kind: 'broken', item: 'built-in/instructions/priming.md', via: ['built-in/presets/default.yaml'], code: 'yaml-syntax', args: {} }],
    }))
    render(
      <LibraryQueryProvider>
        <PresetEditor target={{ kind: 'preset', path: 'built-in/presets/default.yaml' }} readOnly />
      </LibraryQueryProvider>,
    )
    await advance()
    expect(row('priming.md')).toBeTruthy()
    expect(screen.queryByRole('button', { name: /Remove/ })).toBeNull()
    expect(screen.queryByRole('button', { name: 'Save' })).toBeNull()
    expect(screen.queryByRole('button', { name: 'Undo (Ctrl+Z)' })).toBeNull()
    expect(within(screen.getByRole('list', { name: 'Problems' })).getByRole('listitem').textContent).toContain('built-in/instructions/priming.md')
    await advance(PRESET_CHECK_DELAY_MS * 2)
    expect(calls('preset.check')).toEqual([])
  })
})

describe('PresetEditor — problems: the debounced check, the list, the marks', () => {
  it('an unsaved draft is checked once it rests, and the list follows the check; back at the saved state it follows preset.get', async () => {
    answer(`preset.get ${ROOT}`, { ...ROOT_VIEW, problems: [missingInInner] })
    answer('preset.check', {
      save_refuses: false,
      folders: [],
      conflicts: [],
      problems: [{ kind: 'broken', item: 'team/zeta', via: [ROOT], code: 'yaml-syntax', args: {} }],
    })
    await mount()
    const problems = () => within(screen.getByRole('list', { name: 'Problems' })).getAllByRole('listitem').map(li => li.textContent)
    expect(problems()).toEqual(['⚠ team/x.md (via team/p.yaml › team/inner.yaml): not found · will be skipped'])
    fireEvent.click(screen.getByRole('button', { name: 'Remove rules.md' }))
    await advance(PRESET_CHECK_DELAY_MS - 1)
    expect(calls('preset.check')).toEqual([])
    await advance(1)
    await advance()
    expect(calls('preset.check')).toEqual([
      [
        'preset.check',
        { path: ROOT, instructions: [] },
      ],
    ])
    expect(problems()).toHaveLength(1)
    expect(problems()[0]).toMatch(/^⛔ team\/zeta \(via team\/p\.yaml\): /)
    expect(row('zeta').querySelector('[data-row-mark="blocking"]')).not.toBeNull()
    fireEvent.click(screen.getByRole('button', { name: 'Undo (Ctrl+Z)' }))
    expect(problems()).toEqual(['⚠ team/x.md (via team/p.yaml › team/inner.yaml): not found · will be skipped'])
  })

  it('a collapsed preset row carries the worst mark of what it contains, with a "Contains …" tooltip; expanded, it does not', async () => {
    answer(`preset.get ${ROOT}`, {
      ...ROOT_VIEW,
      problems: [missingInInner, { kind: 'broken', item: 'team/y.md', via: [ROOT, 'team/inner.yaml', 'team/deep.yaml'], code: 'yaml-syntax', args: {} }],
    })
    await mount()
    const inside = row('inner.yaml').querySelector('[data-row-inside]')!
    expect(inside.getAttribute('data-row-inside')).toBe('blocking')
    expect(inside.getAttribute('title')).toBe('Contains blocking problems')
    expect(row('inner.yaml').querySelector('[data-row-mark]')).toBeNull()
    fireEvent.click(row('inner.yaml'))
    await advance()
    expect(row('inner.yaml').querySelector('[data-row-inside]')).toBeNull()
    expect(row('deep.yaml').querySelector('[data-row-inside]')!.getAttribute('data-row-inside')).toBe('blocking')
  })

  it('pressing a problem expands the presets it came through, focuses its row and flashes it for about a second', async () => {
    answer(`preset.get ${ROOT}`, { ...ROOT_VIEW, problems: [missingInInner] })
    await mount()
    expect(screen.queryByRole('listitem', { name: 'x.md' })).toBeNull()
    fireEvent.click(within(screen.getByRole('list', { name: 'Problems' })).getByRole('button'))
    await advance()
    const target = row('x.md')
    expect(document.activeElement).toBe(target)
    expect(target.scrollIntoView).toHaveBeenCalled()
    expect(target.hasAttribute('data-flashing')).toBe(true)
    expect(target.textContent).toContain('Not found')
    await advance(ROW_FLASH_MS - 1)
    expect(target.hasAttribute('data-flashing')).toBe(true)
    await advance(1)
    expect(target.hasAttribute('data-flashing')).toBe(false)
  })

  it('a conflict is one red line under the section of the rows it names', async () => {
    answer(`preset.get ${ROOT}`, {
      ...ROOT_VIEW,
      conflicts: [
        {
          kind: 'conflict',
          items: [
            { item: 'team/alpha', via: [ROOT] },
            { item: 'team/zeta', via: [ROOT] },
          ],
          code: 'skill-name-conflict',
          args: { name: 'review' },
        },
      ],
    })
    await mount()
    const skills = screen.getByRole('region', { name: 'Skills' })
    const note = within(skills).getByRole('note')
    expect(note.textContent).toContain('team/alpha, team/zeta')
    expect(note.style.color).toBe('var(--cue-blocking)')
    expect(within(screen.getByRole('region', { name: 'Instructions' })).queryByRole('note')).toBeNull()
  })
})

describe('PresetEditor — rows: nested presets, selection and the card slot', () => {
  it('a preset row press expands it into a read-only list of what that preset holds; a second press folds it', async () => {
    await mount()
    const before = calls('preset.get').length
    fireEvent.click(row('inner.yaml'))
    await advance()
    expect(calls('preset.get').slice(before).map(([, a]) => (a as { path: string }).path)).toEqual(['team/inner.yaml'])
    const nested = screen.getByRole('list', { name: 'inner' })
    expect(within(nested).getAllByRole('listitem').map(li => li.getAttribute('aria-label'))).toEqual(['deep.yaml', 'x.md'])
    expect(within(nested).queryByRole('button', { name: /Remove/ })).toBeNull()
    fireEvent.click(row('inner.yaml'))
    expect(screen.queryByRole('list', { name: 'inner' })).toBeNull()
  })

  it('a row press selects it and hands it to the card slot; noCard draws no card', async () => {
    const cardSlot = vi.fn((selected: { path: string }) => <p data-testid="card">{selected.path}</p>)
    const { unmount } = await mount({ cardSlot })
    fireEvent.click(row('rules.md'))
    expect(screen.getByTestId('card').textContent).toBe('team/rules.md')
    expect(row('rules.md').hasAttribute('data-selected')).toBe(true)
    expect(cardSlot).toHaveBeenLastCalledWith({ key: 'team/rules.md', path: 'team/rules.md', section: 'instructions', chain: [], index: 0 })
    unmount()
    await mount({ cardSlot, noCard: true })
    fireEvent.click(row('rules.md'))
    expect(screen.queryByTestId('card')).toBeNull()
  })

  it('the selected row keeps the inactive fill (editorRow.css) until a row of its editor, or a control on one, holds the focus (C11 · R10)', async () => {
    const { active, inactive } = selectionFills(editorRowCss)
    // Where both match, the active rule wins; and the row component loads the stylesheet.
    expect(classSpecificity(active)).toBeGreaterThan(classSpecificity(inactive))
    expect(editorRowSource).toMatch(/^import '\.\/editorRow\.css'$/m)
    await mount()
    fireEvent.click(row('rules.md'))
    const look = () => ({ active: row('rules.md').matches(active), inactive: row('rules.md').matches(inactive) })
    expect(look()).toEqual({ active: false, inactive: true })
    act(() => row('rules.md').focus())
    expect(look()).toEqual({ active: true, inactive: true })
    act(() => row('alpha').focus())
    expect(look().active).toBe(true)
    act(() => screen.getByRole('button', { name: 'Remove alpha' }).focus())
    expect(look().active).toBe(true)
    act(() => screen.getByRole('button', { name: 'Add to Skills' }).focus())
    expect(look()).toEqual({ active: false, inactive: true })
    expect(row('alpha').matches(inactive)).toBe(false)
  })
})

describe('PresetEditor — review round 1', () => {
  const removeAlphaAndSave = async () => {
    fireEvent.click(screen.getByRole('button', { name: 'Remove alpha' }))
    fireEvent.click(saveButton())
    await advance()
  }
  const outside = async (view: PresetGetOk) => {
    answer(`preset.get ${ROOT}`, view)
    await act(async () => {
      void invalidateLibrary()
    })
    await advance()
  }

  // ADR-0523 d1: the LLM's preset.add under an unsaved edit of another list is not overwritten by Save.
  it('an outside change to another list under an unsaved edit is not sent back by Save', async () => {
    await mount()
    fireEvent.click(screen.getByRole('button', { name: 'Remove alpha' }))
    await outside({ ...ROOT_VIEW, instructions: [...ROOT_VIEW.instructions, { path: 'team/llm.md', line: 9 }] })
    fireEvent.click(saveButton())
    await advance()
    const sent = calls('preset.save').map(([, a]) =>
      Object.keys(a as object).filter(k => k !== 'path' && k !== 'root_generation'),
    )
    expect(sent).toEqual([['skills']])
  })

  it('removing an instruction and saving leaves the unchanged hooks and folders out, so the file keeps what the daemon cannot model there (an unknown-tag hook)', async () => {
    await mount()
    fireEvent.click(screen.getByRole('button', { name: 'Remove rules.md' }))
    fireEvent.click(saveButton())
    await advance()
    const [[, args]] = calls('preset.save') as [string, Record<string, unknown>][]
    expect('hooks' in args).toBe(false)
    expect('folders' in args).toBe(false)
    expect(args.instructions).toEqual([])
  })

  // ADR-0525: an unsaved draft keeps its lists and baseline over an outside change (the hint shows); back at the baseline it is clean,
  //   and the next read brings the outside change in.
  it('an outside change under unsaved edits shows the hint; undone back to the baseline, the next read brings the change in', async () => {
    await mount()
    fireEvent.click(screen.getByRole('button', { name: 'Remove alpha' }))
    await advance()
    await outside({ ...ROOT_VIEW, rev: 'r2', hooks: [] })
    expect(screen.getByText('Original changed meanwhile — saving writes these lists over it')).toBeTruthy()
    expect(row('hooky')).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Undo (Ctrl+Z)' }))
    await advance()
    expect(row('alpha')).toBeTruthy()
    expect(unsaved()).toBeNull()
    await outside({ ...ROOT_VIEW, rev: 'r2', hooks: [] })
    expect(screen.queryByRole('listitem', { name: 'hooky' })).toBeNull()
    expect(unsaved()).toBeNull()
  })

  it('a preset.get started before a save cannot publish its older lists over the committed view', async () => {
    await mount()
    let oldRead: (v: unknown) => void = () => {}
    answer(`preset.get ${ROOT}`, () => new Promise(resolve => (oldRead = resolve)))
    await act(async () => {
      void invalidateLibrary()
    })
    await removeAlphaAndSave()
    expect(unsaved()).toBeNull()
    await act(async () => oldRead(ROOT_VIEW))
    await advance()
    expect(screen.queryByRole('listitem', { name: 'alpha' })).toBeNull()
    expect(screen.getByRole('button', { name: 'Undo (Ctrl+Z)' }).getAttribute('aria-disabled')).toBeNull()
  })

  it('× on the last row of a section keeps the focus in the editor, so Ctrl+Z works without pressing anything first', async () => {
    const dispose = installKeybindings()
    try {
      await mount()
      const remove = screen.getByRole('button', { name: 'Remove hooky' })
      remove.focus()
      fireEvent.click(remove)
      await advance()
      expect(screen.queryByRole('listitem', { name: 'hooky' })).toBeNull()
      expect(screen.getByRole('region', { name: 'Preset p' }).contains(document.activeElement)).toBe(true)
      fireEvent.keyDown(document.activeElement!, { key: 'z', ctrlKey: true })
      await advance()
      expect(row('hooky')).toBeTruthy()
    } finally {
      dispose()
    }
  })

  it('back at the saved state, a new edit within the rest time does not bring the earlier draft\'s check back', async () => {
    answer('preset.check', (args: { skills?: unknown[] }) => ({
      save_refuses: false,
      folders: [],
      conflicts: [],
      problems:
        args.skills?.length === 1
          ? [{ kind: 'broken', item: 'team/zeta', via: [ROOT], code: 'yaml-syntax', args: {} }]
          : [],
    }))
    await mount()
    fireEvent.click(screen.getByRole('button', { name: 'Remove alpha' }))
    await advance(PRESET_CHECK_DELAY_MS)
    await advance()
    expect(calls('preset.check')).toHaveLength(1)
    expect(screen.getByRole('list', { name: 'Problems' })).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Undo (Ctrl+Z)' }))
    await advance(100)
    fireEvent.click(screen.getByRole('button', { name: 'Remove rules.md' }))
    await advance(100)
    expect(calls('preset.check')).toHaveLength(1)
    expect(screen.queryByRole('list', { name: 'Problems' })).toBeNull()
    await advance(PRESET_CHECK_DELAY_MS - 100)
    await advance()
    expect(calls('preset.check')).toHaveLength(2)
    expect((calls('preset.check')[1][1] as { instructions: unknown[] }).instructions).toEqual([])
  })

  it("rows a mount problem names no item for take their own state: an absent mount ⚠, an unusable one ⛔, not-found ⚠ 'Not found'", async () => {
    answer(`preset.get ${ROOT}`, {
      ...ROOT_VIEW,
      instructions: [
        { path: 'gone/a.md', line: 3, state: { code: 'library-unavailable', args: { mount: 'gone', message: 'not a folder' } } },
        { path: 'team/lost.md', line: 4, state: { code: 'not-found', args: { path: 'team/lost.md' } } },
      ],
      skills: [{ path: 'bad/s', line: 5, state: { code: 'library-unavailable', args: { mount: 'bad', message: 'Access is denied.' } } }],
      problems: [
        { kind: 'library_unavailable', code: 'library-unavailable', args: { mount: 'gone', message: 'not a folder' } },
        { kind: 'library_unavailable', code: 'library-unavailable', args: { mount: 'bad', message: 'Access is denied.' } },
      ],
    })
    await mount()
    expect(row('a.md').querySelector('[data-row-mark]')!.getAttribute('data-row-mark')).toBe('warning')
    expect(row('s').querySelector('[data-row-mark]')!.getAttribute('data-row-mark')).toBe('blocking')
    expect(row('lost.md').querySelector('[data-row-mark]')!.getAttribute('data-row-mark')).toBe('warning')
    expect(row('lost.md').textContent).toContain('Not found')
  })

  it('the selection is found again by its key after a remove, and dropped while its row is gone', () => {
    const lists = {
      presets: [],
      instructions: [],
      skills: [
        { path: 'team/zeta', backend: null },
        { path: 'team/alpha', backend: null },
      ],
      hooks: [],
      settings: [],
      folders: [],
    }
    const alpha = { key: 'team/alpha', path: 'team/alpha', section: 'skills' as const, chain: [], index: 1 }
    expect(validSelection(alpha, lists)).toBe(alpha)
    expect(validSelection(alpha, { ...lists, skills: [lists.skills[1]] })).toEqual({ ...alpha, index: 0 })
    expect(validSelection(alpha, { ...lists, skills: [lists.skills[0]] })).toBeNull()
    const inner = { ...alpha, chain: ['team/inner.yaml'], index: null }
    expect(validSelection(inner, lists)).toBe(inner)
  })
})

describe('PresetEditor — a save of a preset with lines this editor cannot show (ADR-0523)', () => {
  const unmodeled = (list: string, index: number, line: number): ProblemRow => ({
    kind: 'broken',
    item: ROOT,
    via: [],
    code: 'item-shape-invalid',
    args: { list, index },
    line,
  })
  const sentLists = () =>
    calls('preset.save').map(([, a]) => ['presets', 'instructions', 'skills', 'hooks', 'settings', 'folders'].filter(k => k in (a as object)))

  it('saves without asking and sends only the list the person changed, also when that list holds such a line', async () => {
    answer(`preset.get ${ROOT}`, { ...ROOT_VIEW, problems: [unmodeled('skills', 1, 5), unmodeled('instructions', 0, 8)] })
    await mount()
    fireEvent.click(screen.getByRole('button', { name: 'Remove alpha' }))
    fireEvent.click(saveButton())
    await advance()
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(sentLists()).toEqual([['skills']])
    expect(calls('preset.save')[0][1]).toMatchObject({ path: ROOT, skills: [{ path: 'team/zeta', harness: 'codex' }] })
  })

  it('Ctrl+S saves without asking too, sending each changed list', async () => {
    answer(`preset.get ${ROOT}`, { ...ROOT_VIEW, problems: [unmodeled('hooks', 1, 9)] })
    const dispose = installKeybindings()
    try {
      await mount()
      fireEvent.click(screen.getByRole('button', { name: 'Remove hooky' }))
      fireEvent.click(screen.getByRole('button', { name: 'Remove rules.md' }))
      row('alpha').focus()
      fireEvent.keyDown(document.activeElement!, { key: 's', ctrlKey: true })
      await advance()
      expect(screen.queryByRole('alertdialog')).toBeNull()
      expect(sentLists()).toEqual([['instructions', 'hooks']])
      expect(unsaved()).toBeNull()
    } finally {
      dispose()
    }
  })
})

describe('PresetEditor — the missing row', () => {
  it('reads "Not found · [Relink] ×": the relink button sits right after "Not found", before ×', async () => {
    answer(`preset.get ${ROOT}`, {
      ...ROOT_VIEW,
      problems: [{ kind: 'missing', item: 'team/rules.md', via: [ROOT], code: 'not-found', args: {} }],
    })
    await mount()
    const missing = row('rules.md')
    const notFound = within(missing).getByText('Not found')
    const relink = within(missing).getByRole('button', { name: /Relink/ })
    const remove = within(missing).getByRole('button', { name: 'Remove rules.md' })
    expect(notFound.compareDocumentPosition(relink) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    expect(notFound.nextElementSibling).toBe(relink.closest('[data-row-key] > *'))
    expect(relink.compareDocumentPosition(remove) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
  })
})

describe('PresetEditor — review round 2: one save at a time', () => {
  it('Save is off and Ctrl+S sends nothing while a save is out; once it answers, the next save goes', async () => {
    const dispose = installKeybindings()
    try {
      let reply: (v: unknown) => void = () => {}
      answer('preset.save', (args: Parameters<typeof savedAs>[0]) => new Promise(resolve => (reply = () => resolve(savedAs(args)))))
      await mount()
      fireEvent.click(screen.getByRole('button', { name: 'Remove alpha' }))
      fireEvent.click(saveButton())
      await advance()
      fireEvent.click(screen.getByRole('button', { name: 'Remove rules.md' }))
      expect(saveButton().getAttribute('aria-disabled')).toBe('true')
      row('zeta').focus()
      fireEvent.keyDown(document.activeElement!, { key: 's', ctrlKey: true })
      await advance()
      expect(calls('preset.save')).toHaveLength(1)
      await act(async () => reply(undefined))
      await advance()
      expect(unsaved()).not.toBeNull()
      expect(saveButton().getAttribute('aria-disabled')).toBeNull()
      fireEvent.click(saveButton())
      await advance()
      await act(async () => reply(undefined))
      await advance()
      expect(calls('preset.save')).toHaveLength(2)
      expect((calls('preset.save')[1][1] as { instructions: unknown[] }).instructions).toEqual([])
      expect(unsaved()).toBeNull()
    } finally {
      dispose()
    }
  })

  it('a hook removed by a save and restored by Undo while that save is out goes back with the next save', async () => {
    let reply: (v: unknown) => void = () => {}
    answer('preset.save', (args: Parameters<typeof savedAs>[0]) => new Promise(resolve => (reply = () => resolve(savedAs(args)))))
    await mount()
    fireEvent.click(screen.getByRole('button', { name: 'Remove hooky' }))
    fireEvent.click(saveButton())
    await advance()
    fireEvent.click(screen.getByRole('button', { name: 'Undo (Ctrl+Z)' }))
    fireEvent.click(screen.getByRole('button', { name: 'Remove rules.md' }))
    await act(async () => reply(undefined))
    await advance()
    fireEvent.click(saveButton())
    await advance()
    await act(async () => reply(undefined))
    await advance()
    expect((calls('preset.save')[0][1] as { hooks?: unknown }).hooks).toEqual([])
    expect((calls('preset.save')[1][1] as { hooks?: unknown }).hooks).toEqual([{ path: 'team/hooky', harness: null }])
  })

  it('a failure arriving after more edits still shows, and stays until dismissed', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    let refuse: (e: unknown) => void = () => {}
    answer('preset.save', () => new Promise((_, reject) => (refuse = reject)))
    await mount()
    fireEvent.click(screen.getByRole('button', { name: 'Remove alpha' }))
    fireEvent.click(saveButton())
    await advance()
    fireEvent.click(screen.getByRole('button', { name: 'Remove rules.md' }))
    await act(async () => refuse(new Error('connection lost')))
    await advance()
    expect(screen.getByRole('alert').textContent).toBe('Last save failed: the save may not have completed — save again to be sure')
    fireEvent.click(screen.getByRole('button', { name: 'Remove hooky' }))
    expect(screen.getByRole('alert').textContent).toBe('Last save failed: the save may not have completed — save again to be sure')
    fireEvent.click(screen.getByRole('button', { name: 'Dismiss' }))
    expect(screen.queryByRole('alert')).toBeNull()
  })

  it('the failure line goes with the next successful save', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    answer('preset.save', new Error('connection lost'))
    await mount()
    fireEvent.click(screen.getByRole('button', { name: 'Remove alpha' }))
    fireEvent.click(saveButton())
    await advance()
    expect(screen.getByRole('alert').textContent).toBe('Last save failed: the save may not have completed — save again to be sure')
    answer('preset.save', savedAs)
    fireEvent.click(saveButton())
    await advance()
    expect(screen.queryByRole('alert')).toBeNull()
    expect(unsaved()).toBeNull()
  })
})

describe('PresetEditor — folder rows', () => {
  it('a missing folder reads "Folder not found — <path>" with no Relink; an unreadable one says "Cannot be read"', async () => {
    answer(`preset.get ${ROOT}`, {
      ...ROOT_VIEW,
      folders: [
        { path: 'D:/gone', line: 8, status: 'missing' },
        { path: 'D:/locked', line: 9, status: 'unreadable' },
      ],
      problems: [
        { kind: 'missing', item: 'folder:D:/gone', via: [ROOT], code: 'folder-not-found', args: { path: 'D:/gone' } },
        { kind: 'broken', item: 'folder:D:/locked', via: [ROOT], code: 'folder-unreadable', args: { path: 'D:/locked' } },
      ],
    })
    await mount()
    const gone = row('D:\\gone')
    expect(within(gone).getByText('Folder not found — D:\\gone')).toBeTruthy()
    expect(within(gone).queryByText('Not found')).toBeNull()
    expect(within(gone).queryByRole('button', { name: /Relink/ })).toBeNull()
    expect(gone.querySelector('[data-row-mark]')!.getAttribute('data-row-mark')).toBe('warning')
    const locked = row('D:\\locked')
    expect(within(locked).getByText('Cannot be read')).toBeTruthy()
    expect(locked.querySelector('[data-row-mark]')!.getAttribute('data-row-mark')).toBe('blocking')
  })
})

describe('PresetEditor — the shared draft in the shell (ADR-0522 · ADR-0525)', () => {
  const editors = () => screen.getAllByRole('region', { name: 'Preset p' })
  const rowIn = (editor: HTMLElement, name: string) => within(editor).getByRole('listitem', { name })
  const writes = () => shell.callsOf('draft_write').map(a => a.current as { instructions: { path: string }[] })

  async function mountTwo() {
    render(
      <LibraryQueryProvider>
        <PresetEditor target={{ kind: 'preset', path: ROOT }} />
        <PresetEditor target={{ kind: 'preset', path: ROOT }} />
      </LibraryQueryProvider>,
    )
    await untilDrawn(advance, 2)
  }

  it('opens one view per editor and closes it when the editor goes', async () => {
    const { unmount } = await mount()
    expect(shell.callsOf('draft_open')).toEqual([{ daemonId: 'd', path: ROOT }])
    expect(shell.entry('d', ROOT)!.views).toBe(1)
    unmount()
    await advance()
    expect(shell.callsOf('draft_close')).toEqual([{ daemonId: 'd', path: ROOT }])
    // A clean draft with no view goes.
    expect(shell.entry('d', ROOT)).toBeUndefined()
  })

  it('an edit in one view shows in the other at once and keeps that view\'s selection; a notice not newer is ignored', async () => {
    await mountTwo()
    const [a, b] = editors()
    fireEvent.click(rowIn(b, 'rules.md'))
    fireEvent.click(within(a).getByRole('button', { name: 'Remove alpha' }))
    await advance()
    expect(within(b).queryByRole('listitem', { name: 'alpha' })).toBeNull()
    expect(within(b).getByLabelText('Unsaved changes')).toBeTruthy()
    expect(rowIn(b, 'rules.md').hasAttribute('data-selected')).toBe(true)
    // Undo in the view that only mirrored the edit steps back through what it showed.
    fireEvent.click(within(b).getByRole('button', { name: 'Undo (Ctrl+Z)' }))
    await advance()
    expect(rowIn(a, 'alpha')).toBeTruthy()
    const stale = shell.entry('d', ROOT)!
    await act(async () => {
      shell.emit('preset-draft:updated', {
        daemon_id: 'd',
        path: ROOT,
        rev: 1,
        current: { ...(stale.current as object), skills: [] },
        baseline: stale.baseline,
        base_rev: 'r1',
        dirty: true,
        saving: false,
        baseline_unknown: false,
        map: null,
      })
    })
    expect(rowIn(a, 'alpha')).toBeTruthy()
    expect(rowIn(b, 'zeta')).toBeTruthy()
  })

  it('undo is an ordinary write of the earlier lists, also after a save', async () => {
    await mount()
    fireEvent.click(screen.getByRole('button', { name: 'Remove rules.md' }))
    await advance()
    fireEvent.click(saveButton())
    await advance()
    expect(unsaved()).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: 'Undo (Ctrl+Z)' }))
    await advance()
    expect(writes().map(w => w.instructions.map(i => i.path))).toEqual([[], ['team/rules.md']])
    expect(unsaved()).not.toBeNull()
  })

  it('[Revert] sits before [Save], asks nothing, puts the baseline back and reads the preset again', async () => {
    await mount()
    const revert = screen.getByRole('button', { name: 'Revert' }) as HTMLButtonElement
    expect(revert.getAttribute('aria-disabled')).toBe('true')
    expect(revert.compareDocumentPosition(saveButton()) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Remove alpha' }))
    await advance()
    expect(revert.getAttribute('aria-disabled')).toBeNull()
    const reads = calls('preset.get').length
    fireEvent.click(revert)
    await advance()
    await advance()
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(shell.callsOf('draft_revert')).toEqual([{ daemonId: 'd', path: ROOT }])
    expect(row('alpha')).toBeTruthy()
    expect(unsaved()).toBeNull()
    expect(calls('preset.get').length).toBeGreaterThan(reads)
  })

  it('a save failure shows only in the view that asked', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    answer('preset.save', new Error('connection lost'))
    await mountTwo()
    const [a, b] = editors()
    fireEvent.click(within(a).getByRole('button', { name: 'Remove alpha' }))
    await advance()
    fireEvent.click(within(a).getByRole('button', { name: 'Save' }))
    await advance()
    expect(within(a).getByRole('alert').textContent).toBe('Last save failed: the save may not have completed — save again to be sure')
    expect(within(b).queryByRole('alert')).toBeNull()
    expect(within(b).getByLabelText('Unsaved changes')).toBeTruthy()
  })

  it('a structural map rewrites every step of the undo history once per operation, so an undo never writes the old path back', async () => {
    await mount()
    fireEvent.click(screen.getByRole('button', { name: 'Remove rules.md' }))
    await advance()
    const now = shell.entry('d', ROOT)!
    const notice = {
      daemon_id: 'd',
      path: ROOT,
      rev: now.rev,
      current: now.current,
      baseline: now.baseline,
      base_rev: 'r1',
      dirty: true,
      saving: false,
      baseline_unknown: false,
      // Folder prefix rows: applied twice they would nest the folder twice.
      map: { op: 41, mapping: [{ from: 'team', to: 'team/sub', exact: false }], removed: [], removed_exact: [], moved: [], displaced: [] },
    }
    await act(async () => {
      shell.emit('preset-draft:updated', notice)
      shell.emit('preset-draft:updated', notice)
    })
    fireEvent.click(screen.getByRole('button', { name: 'Undo (Ctrl+Z)' }))
    await advance()
    expect(writes()[writes().length - 1].instructions).toEqual([{ path: 'team/sub/rules.md', harness: null }])
  })

  it('a draft the shell no longer holds is opened and read again, and the change it refused goes in', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    await mount()
    shell.refuseNext('draft_write', 'draft-gone')
    const reads = calls('preset.get').length
    fireEvent.click(screen.getByRole('button', { name: 'Remove alpha' }))
    for (let i = 0; i < 20 && shell.callsOf('draft_open').length < 2; i++) await advance()
    await untilDrawn(advance)
    await advance()
    expect(shell.callsOf('draft_open')).toHaveLength(2)
    const reopened = shell.calls.map(c => c.cmd).lastIndexOf('draft_open')
    // Read again after the second open: a preset.get, and its answer handed to the shell.
    expect(calls('preset.get').length).toBeGreaterThan(reads)
    expect(shell.calls.slice(reopened).map(c => c.cmd)).toContain('draft_refresh')
    expect((shell.entry('d', ROOT)!.current as { skills: { path: string }[] }).skills.map(s => s.path)).toEqual(['team/zeta'])
    expect(screen.queryByRole('alert')).toBeNull()
  })

  // A read is the shell's only when it started after this view's open, and each answer goes with its own start.
  it('a cached older answer is not the baseline of a freshly opened draft; the read after the open is', async () => {
    const { unmount } = await mount()
    unmount()
    await advance()
    expect(shell.entry('d', ROOT)).toBeUndefined()
    // The file changed meanwhile, and its reads are slow.
    const pending: ((v: unknown) => void)[] = []
    answer(`preset.get ${ROOT}`, () => new Promise(resolve => pending.push(resolve)))
    const before = shell.callsOf('draft_refresh').length
    render(
      <LibraryQueryProvider>
        <PresetEditor target={{ kind: 'preset', path: ROOT }} />
      </LibraryQueryProvider>,
    )
    for (let i = 0; i < 20 && shell.callsOf('draft_open').length < 2; i++) await advance()
    await advance()
    // The cached answer is drawn by the query, never handed to the new draft.
    expect(shell.callsOf('draft_refresh').length).toBe(before)
    const changed = { ...ROOT_VIEW, rev: 'r2', hooks: [] }
    for (let i = 0; i < 20 && screen.queryByRole('list', { name: 'Hooks' })?.querySelector('[aria-label="hooky"]') !== null; i++) {
      await act(async () => pending.splice(0).forEach(resolve => resolve(changed)))
      await advance()
    }
    await untilDrawn(advance)
    expect((shell.entry('d', ROOT)!.baseline as { hooks: unknown[] }).hooks).toEqual([])
    expect(screen.queryByRole('listitem', { name: 'hooky' })).toBeNull()
    expect(shell.callsOf('draft_refresh').slice(before).every(a => (a.file as { rev: string }).rev === 'r2')).toBe(true)
  })

  it('a failed read does not lend its start to a later read', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    await mount()
    answer(`preset.get ${ROOT}`, new Error('link lost'))
    await act(async () => {
      void invalidateLibrary()
    })
    await advance()
    // A save moves the baseline past that failed read's start.
    fireEvent.click(screen.getByRole('button', { name: 'Remove alpha' }))
    await advance()
    fireEvent.click(saveButton())
    await advance()
    expect(unsaved()).toBeNull()
    // The saved file, and an outside change to it: a clean draft takes it.
    answer(`preset.get ${ROOT}`, { ...ROOT_VIEW, rev: 'r3', skills: [{ path: 'team/zeta', harness: 'codex', line: 4 }], hooks: [] })
    await act(async () => {
      void invalidateLibrary()
    })
    await advance()
    await advance()
    expect(screen.queryByRole('listitem', { name: 'hooky' })).toBeNull()
    expect(unsaved()).toBeNull()
  })

  // A preset read is the daemon's whose id `library.status` gave it.
  it('after the daemon changes, the other daemon\'s cached answer never seeds the new daemon\'s draft', async () => {
    await mount()
    const pending: ((v: unknown) => void)[] = []
    answer('library.status', { daemon_id: 'e', mounts: [], config: '', suggested_new: '', root_generation: 7 })
    answer(`preset.get ${ROOT}`, () => new Promise(resolve => pending.push(resolve)))
    await act(async () => {
      void invalidateLibrary()
    })
    for (let i = 0; i < 20 && !shell.callsOf('draft_open').some(a => a.daemonId === 'e'); i++) await advance()
    await advance()
    const refreshesOfE = () => shell.callsOf('draft_refresh').filter(a => a.daemonId === 'e')
    expect(refreshesOfE()).toEqual([])
    // Nor does the editor show what d said about the preset while e's read is out.
    expect(screen.queryByText('Used by 2 agents')).toBeNull()
    const ofE = preset(ROOT, { skills: [{ path: 'team/e-only', line: 1 }] })
    for (let i = 0; i < 20 && screen.queryByRole('listitem', { name: 'e-only' }) === null; i++) {
      await act(async () => pending.splice(0).forEach(resolve => resolve(ofE)))
      await advance()
    }
    expect(screen.getByRole('listitem', { name: 'e-only' })).toBeTruthy()
    expect(refreshesOfE().length).toBeGreaterThan(0)
    expect(refreshesOfE().every(a => (a.file as { lists: { skills: { path: string }[] } }).lists.skills.map(s => s.path).join() === 'team/e-only')).toBe(true)
  })

  it('a read-only preset has no draft in the shell', async () => {
    await mount({ readOnly: true })
    expect(shell.calls).toEqual([])
    expect(row('rules.md')).toBeTruthy()
  })
})

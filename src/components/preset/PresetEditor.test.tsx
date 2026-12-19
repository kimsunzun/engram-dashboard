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
import type { PresetGetOk, ProblemRow } from '../../api/busTypes'
import { installKeybindings } from '../../commands/keybindings'
import { __resetRegistryForTest, CommandFailure, register } from '../../commands/registry'
import { clearLibraryQueriesForTest, invalidateLibrary, LibraryQueryProvider } from '../../slots/library/libraryQueries'
import editorRowCss from './editorRow.css?raw'
import PresetEditor, { PRESET_CHECK_DELAY_MS, ROW_FLASH_MS, validSelection, type PresetEditorProps } from './PresetEditor'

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
    { path: 'team/zeta', backend: 'codex', line: 4 },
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
  return preset(args.path, {
    presets: rows(args.presets!),
    instructions: rows(args.instructions!),
    skills: rows(args.skills!),
    // Left out = the file's own list stays.
    hooks: args.hooks ? rows(args.hooks) : ROOT_VIEW.hooks,
    settings: rows(args.settings!),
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
  await advance()
  return rendered
}

const row = (name: string) => screen.getByRole('listitem', { name })
const unsaved = () => screen.queryByLabelText('Unsaved changes')
const saveButton = () => screen.getByRole('button', { name: 'Save' }) as HTMLButtonElement

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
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
    expect(saveButton().disabled).toBe(true)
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

describe('PresetEditor — edits, undo / redo and [Save]', () => {
  it('× removes a row into the draft: ● shows and Save lights; ↶ brings it back and clears ●; ↷ removes it again', async () => {
    await mount()
    fireEvent.click(screen.getByRole('button', { name: 'Remove rules.md' }))
    expect(screen.queryByRole('listitem', { name: 'rules.md' })).toBeNull()
    expect(unsaved()).not.toBeNull()
    expect(saveButton().disabled).toBe(false)
    fireEvent.click(screen.getByRole('button', { name: 'Undo (Ctrl+Z)' }))
    expect(row('rules.md')).toBeTruthy()
    expect(unsaved()).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: 'Redo (Ctrl+Shift+Z)' }))
    expect(screen.queryByRole('listitem', { name: 'rules.md' })).toBeNull()
    expect(calls('preset.save')).toEqual([])
  })

  it('Save writes the draft under the root generation it was read in; the ● clears, and an undo past the save brings it back', async () => {
    await mount()
    fireEvent.click(screen.getByRole('button', { name: 'Remove alpha' }))
    fireEvent.click(saveButton())
    await advance()
    expect(calls('preset.save')).toEqual([
      [
        'preset.save',
        {
          path: ROOT,
          presets: [{ path: 'team/inner.yaml' }],
          instructions: [{ path: 'team/rules.md', backend: null }],
          skills: [{ path: 'team/zeta', backend: 'codex' }],
          settings: [{ path: 'team/s.yaml' }],
          root_generation: 7,
        },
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
    fireEvent.click(screen.getByRole('button', { name: 'Remove rules.md' }))
    await act(async () => reply(preset(ROOT, { skills: [{ path: 'team/zeta', backend: 'codex', line: 4 }] })))
    await advance()
    expect(unsaved()).not.toBeNull()
    expect(screen.queryByRole('listitem', { name: 'rules.md' })).toBeNull()
  })

  it('a failed save keeps the draft and says why under the head', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    answer('preset.save', new Error('connection lost'))
    await mount()
    fireEvent.click(screen.getByRole('button', { name: 'Remove alpha' }))
    fireEvent.click(saveButton())
    await advance()
    expect(screen.getByRole('alert').textContent).toBe('Last save failed: connection lost')
    expect(unsaved()).not.toBeNull()
  })

  it('Ctrl+Z, Ctrl+Y and Ctrl+S reach the editor holding the focus through the key table', async () => {
    const dispose = installKeybindings(undefined, false)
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
    answer('preset.get built-in/default', preset('built-in/default', {
      instructions: [{ path: 'built-in/priming', line: 1 }],
      problems: [{ kind: 'broken', item: 'built-in/priming', via: ['built-in/default'], code: 'yaml-syntax', args: {} }],
    }))
    render(
      <LibraryQueryProvider>
        <PresetEditor target={{ kind: 'preset', path: 'built-in/default' }} readOnly />
      </LibraryQueryProvider>,
    )
    await advance()
    expect(row('priming')).toBeTruthy()
    expect(screen.queryByRole('button', { name: /Remove/ })).toBeNull()
    expect(screen.queryByRole('button', { name: 'Save' })).toBeNull()
    expect(screen.queryByRole('button', { name: 'Undo (Ctrl+Z)' })).toBeNull()
    expect(within(screen.getByRole('list', { name: 'Problems' })).getByRole('listitem').textContent).toContain('built-in/priming')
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
        {
          path: ROOT,
          presets: [{ path: 'team/inner.yaml' }],
          instructions: [],
          skills: [
            { path: 'team/zeta', backend: 'codex' },
            { path: 'team/alpha', backend: null },
          ],
          settings: [{ path: 'team/s.yaml' }],
        },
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
    fireEvent.click(row('inner.yaml'))
    await advance()
    // The second read of the preset is the one sent after library.status answered (the root generation pairs with it).
    expect(calls('preset.get').map(([, a]) => (a as { path: string }).path)).toEqual([ROOT, ROOT, 'team/inner.yaml'])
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
    const rules = [...editorRowCss.replace(/\/\*[\s\S]*?\*\//g, '').matchAll(/([^{}]+)\{([^}]*)\}/g)]
    const selectorsFilling = (fill: string) => rules.filter(m => m[2].includes(fill)).flatMap(m => m[1].split(',').map(s => s.trim()))
    const active = selectorsFilling('var(--row-selected-bg)')
    const inactive = selectorsFilling('var(--row-selected-inactive-bg)')
    expect([active.length, inactive.length]).toEqual([1, 1])
    await mount()
    fireEvent.click(row('rules.md'))
    const look = () => ({ active: row('rules.md').matches(active[0]), inactive: row('rules.md').matches(inactive[0]) })
    expect(look()).toEqual({ active: false, inactive: true })
    act(() => row('rules.md').focus())
    expect(look()).toEqual({ active: true, inactive: true })
    act(() => row('alpha').focus())
    expect(look().active).toBe(true)
    act(() => screen.getByRole('button', { name: 'Remove alpha' }).focus())
    expect(look().active).toBe(true)
    act(() => screen.getByRole('button', { name: 'Add to Skills' }).focus())
    expect(look()).toEqual({ active: false, inactive: true })
    expect(row('alpha').matches(inactive[0])).toBe(false)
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

  it('after an outside change under unsaved edits, undoing back to the old saved lists still shows ●', async () => {
    await mount()
    fireEvent.click(screen.getByRole('button', { name: 'Remove alpha' }))
    await outside({ ...ROOT_VIEW, hooks: [] })
    fireEvent.click(screen.getByRole('button', { name: 'Undo (Ctrl+Z)' }))
    expect(row('alpha')).toBeTruthy()
    expect(unsaved()).not.toBeNull()
  })

  it('a save reply that arrives after the draft was started afresh marks nothing in the new draft and keeps its unsaved edit', async () => {
    let reply: (v: unknown) => void = () => {}
    answer('preset.save', () => new Promise(resolve => (reply = resolve)))
    await mount()
    await removeAlphaAndSave()
    fireEvent.click(screen.getByRole('button', { name: 'Undo (Ctrl+Z)' }))
    expect(unsaved()).toBeNull()
    // The file changed outside while the draft was clean: a fresh draft.
    await outside({ ...ROOT_VIEW, hooks: [] })
    fireEvent.click(screen.getByRole('button', { name: 'Remove rules.md' }))
    await act(async () =>
      reply(savedAs({ ...ROOT_VIEW, skills: [{ path: 'team/zeta', backend: 'codex' }] } as unknown as Parameters<typeof savedAs>[0])),
    )
    await advance()
    expect(unsaved()).not.toBeNull()
    expect(screen.queryByRole('listitem', { name: 'rules.md' })).toBeNull()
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
    expect((screen.getByRole('button', { name: 'Undo (Ctrl+Z)' }) as HTMLButtonElement).disabled).toBe(false)
  })

  it('× on the last row of a section keeps the focus in the editor, so Ctrl+Z works without pressing anything first', async () => {
    const dispose = installKeybindings(undefined, false)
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
    answer('preset.check', (args: { instructions: unknown[] }) => ({
      save_refuses: false,
      folders: [],
      conflicts: [],
      problems:
        args.instructions.length === 1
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

describe('PresetEditor — a save that would drop lines this editor cannot show', () => {
  const unmodeled = (list: string, index: number, line: number): ProblemRow => ({
    kind: 'broken',
    item: ROOT,
    via: [],
    code: 'item-shape-invalid',
    args: { list, index },
    line,
  })
  const dialog = () => screen.queryByRole('alertdialog')

  it('asks first, naming each line; Cancel sends nothing and keeps the draft', async () => {
    answer(`preset.get ${ROOT}`, { ...ROOT_VIEW, problems: [unmodeled('instructions', 1, 5), unmodeled('skills', 0, 8)] })
    await mount()
    fireEvent.click(screen.getByRole('button', { name: 'Remove alpha' }))
    fireEvent.click(saveButton())
    await advance()
    expect(within(dialog()!).getByRole('heading').textContent).toBe('Save and drop 2 lines this editor cannot show?')
    expect(within(dialog()!).getAllByRole('listitem').map(li => li.textContent)).toEqual([
      expect.stringMatching(/^Instructions · team\/p\.yaml \(line 5\): /),
      expect.stringMatching(/^Skills · team\/p\.yaml \(line 8\): /),
    ])
    fireEvent.click(screen.getByTestId('preset-drop-unmodeled-cancel'))
    await advance()
    expect(dialog()).toBeNull()
    expect(calls('preset.save')).toEqual([])
    expect(unsaved()).not.toBeNull()
  })

  it('Ctrl+S asks too, and confirming saves', async () => {
    answer(`preset.get ${ROOT}`, { ...ROOT_VIEW, problems: [unmodeled('settings', 2, 9)] })
    const dispose = installKeybindings(undefined, false)
    try {
      await mount()
      fireEvent.click(screen.getByRole('button', { name: 'Remove alpha' }))
      row('rules.md').focus()
      fireEvent.keyDown(document.activeElement!, { key: 's', ctrlKey: true })
      await advance()
      expect(within(dialog()!).getByRole('heading').textContent).toBe('Save and drop 1 line this editor cannot show?')
      fireEvent.click(screen.getByTestId('preset-drop-unmodeled-confirm'))
      await advance()
      expect(calls('preset.save')).toHaveLength(1)
      expect(unsaved()).toBeNull()
    } finally {
      dispose()
    }
  })

  it('does not ask when the lines sit only in a list the save leaves out (unchanged hooks)', async () => {
    answer(`preset.get ${ROOT}`, { ...ROOT_VIEW, problems: [unmodeled('hooks', 1, 9)] })
    await mount()
    fireEvent.click(screen.getByRole('button', { name: 'Remove alpha' }))
    fireEvent.click(saveButton())
    await advance()
    expect(dialog()).toBeNull()
    expect(calls('preset.save')).toHaveLength(1)
  })

  it('asks when the save sends that list (the hooks were changed)', async () => {
    answer(`preset.get ${ROOT}`, { ...ROOT_VIEW, problems: [unmodeled('hooks', 1, 9)] })
    await mount()
    fireEvent.click(screen.getByRole('button', { name: 'Remove hooky' }))
    fireEvent.click(saveButton())
    await advance()
    expect(dialog()).not.toBeNull()
    expect(calls('preset.save')).toEqual([])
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

describe('PresetEditor — review round 2: the root generation', () => {
  const STATUS = { daemon_id: 'd', mounts: [], config: '', suggested_new: '' }
  const stale = () => new BusCommandError({ code: 'CONFLICT', message: 'stale', args: { code: 'root-generation-stale' } })
  const generationSent = (n: number) => (calls('preset.save')[n][1] as { root_generation: number }).root_generation
  const dialog = () => screen.queryByRole('alertdialog')
  const changeGeneration = async (generation: number) => {
    answer('library.status', { ...STATUS, root_generation: generation })
    await act(async () => {
      void invalidateLibrary()
    })
    await advance()
  }

  it('Save stays off until a read sent after the library.status answer binds a generation, and saves under it', async () => {
    let status: (v: unknown) => void = () => {}
    answer('library.status', () => new Promise(resolve => (status = resolve)))
    await mount()
    fireEvent.click(screen.getByRole('button', { name: 'Remove alpha' }))
    expect(unsaved()).not.toBeNull()
    expect(saveButton().disabled).toBe(true)
    expect(screen.getByRole('status').textContent).toBe('Waiting for the library to answer…')
    expect(calls('preset.get')).toHaveLength(1)
    await act(async () => status({ ...STATUS, root_generation: 9 }))
    await advance()
    expect(calls('preset.get')).toHaveLength(2)
    expect(saveButton().disabled).toBe(false)
    expect(screen.queryByRole('status')).toBeNull()
    fireEvent.click(saveButton())
    await advance()
    expect(generationSent(0)).toBe(9)
  })

  it('a new generation unbinds an unsaved draft until the preset is read again, then it saves under the new one with its edits', async () => {
    await mount()
    fireEvent.click(screen.getByRole('button', { name: 'Remove alpha' }))
    const reads: ((v: unknown) => void)[] = []
    answer(`preset.get ${ROOT}`, () => new Promise(resolve => reads.push(resolve)))
    await changeGeneration(8)
    expect(saveButton().disabled).toBe(true)
    await act(async () => reads.forEach(read => read(ROOT_VIEW)))
    await advance()
    expect(saveButton().disabled).toBe(false)
    expect(screen.queryByRole('listitem', { name: 'alpha' })).toBeNull()
    fireEvent.click(saveButton())
    await advance()
    expect(generationSent(0)).toBe(8)
    expect(unsaved()).toBeNull()
  })

  it('a failed paired read is sent again on the next library trigger at the same generation: it binds, Save lights, the line goes', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    let reads = 0
    answer(`preset.get ${ROOT}`, () => {
      reads += 1
      if (reads === 2) throw new Error('flaky')
      return ROOT_VIEW
    })
    await mount()
    fireEvent.click(screen.getByRole('button', { name: 'Remove alpha' }))
    expect(saveButton().disabled).toBe(true)
    expect(screen.getByRole('alert').textContent).toBe('This preset could not be read: flaky')
    expect(screen.queryByRole('status')).toBeNull()
    await act(async () => {
      void invalidateLibrary()
    })
    await advance()
    expect(saveButton().disabled).toBe(false)
    expect(screen.queryByRole('alert')).toBeNull()
    fireEvent.click(saveButton())
    await advance()
    expect(generationSent(0)).toBe(7)
    expect(unsaved()).toBeNull()
  })

  it('a clean draft takes the new generation too, though the preset reads the same', async () => {
    await mount()
    await changeGeneration(8)
    fireEvent.click(screen.getByRole('button', { name: 'Remove alpha' }))
    fireEvent.click(saveButton())
    await advance()
    expect(generationSent(0)).toBe(8)
  })

  it('a stale refusal of an unsaved draft asks to save it as it is now; confirming re-reads library.status and saves under that', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    let refuse = true
    answer('preset.save', (args: Parameters<typeof savedAs>[0]) => {
      if (refuse) {
        refuse = false
        throw stale()
      }
      return savedAs(args)
    })
    await mount()
    fireEvent.click(screen.getByRole('button', { name: 'Remove alpha' }))
    fireEvent.click(saveButton())
    await advance()
    expect(within(dialog()!).getByRole('heading').textContent).toBe('Save to team/p.yaml as it is now?')
    expect(dialog()!.textContent).toContain('The library folders changed since this preset was read.')
    answer('library.status', { ...STATUS, root_generation: 8 })
    const statusReads = calls('library.status').length
    fireEvent.click(screen.getByTestId('preset-save-stale-confirm'))
    await advance()
    expect(calls('library.status')).toHaveLength(statusReads + 1)
    expect(calls('preset.save')).toHaveLength(2)
    expect(generationSent(0)).toBe(7)
    expect(generationSent(1)).toBe(8)
    expect(unsaved()).toBeNull()
    expect(screen.queryByRole('alert')).toBeNull()
  })

  it('Cancel keeps the draft and the failure line, and sends nothing more', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    answer('preset.save', stale())
    await mount()
    fireEvent.click(screen.getByRole('button', { name: 'Remove alpha' }))
    fireEvent.click(saveButton())
    await advance()
    fireEvent.click(screen.getByTestId('preset-save-stale-cancel'))
    await advance()
    expect(dialog()).toBeNull()
    expect(calls('preset.save')).toHaveLength(1)
    expect(unsaved()).not.toBeNull()
    expect(screen.getByRole('alert').textContent).toBe('Last save failed: the library folders changed since this preset was read')
  })

  it('a stale refusal of a draft undone back to the file asks nothing', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    let refuse: (e: unknown) => void = () => {}
    answer('preset.save', () => new Promise((_, reject) => (refuse = reject)))
    await mount()
    fireEvent.click(screen.getByRole('button', { name: 'Remove alpha' }))
    fireEvent.click(saveButton())
    fireEvent.click(screen.getByRole('button', { name: 'Undo (Ctrl+Z)' }))
    expect(unsaved()).toBeNull()
    await act(async () => refuse(stale()))
    await advance()
    expect(dialog()).toBeNull()
  })
})

describe('PresetEditor — review round 2: one save at a time', () => {
  it('Save is off and Ctrl+S sends nothing while a save is out; once it answers, the next save goes', async () => {
    const dispose = installKeybindings(undefined, false)
    try {
      let reply: (v: unknown) => void = () => {}
      answer('preset.save', (args: Parameters<typeof savedAs>[0]) => new Promise(resolve => (reply = () => resolve(savedAs(args)))))
      await mount()
      fireEvent.click(screen.getByRole('button', { name: 'Remove alpha' }))
      fireEvent.click(saveButton())
      fireEvent.click(screen.getByRole('button', { name: 'Remove rules.md' }))
      expect(saveButton().disabled).toBe(true)
      row('zeta').focus()
      fireEvent.keyDown(document.activeElement!, { key: 's', ctrlKey: true })
      await advance()
      expect(calls('preset.save')).toHaveLength(1)
      await act(async () => reply(undefined))
      await advance()
      expect(unsaved()).not.toBeNull()
      expect(saveButton().disabled).toBe(false)
      fireEvent.click(saveButton())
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
    fireEvent.click(screen.getByRole('button', { name: 'Undo (Ctrl+Z)' }))
    fireEvent.click(screen.getByRole('button', { name: 'Remove rules.md' }))
    await act(async () => reply(undefined))
    await advance()
    fireEvent.click(saveButton())
    await act(async () => reply(undefined))
    await advance()
    expect((calls('preset.save')[0][1] as { hooks?: unknown }).hooks).toEqual([])
    expect((calls('preset.save')[1][1] as { hooks?: unknown }).hooks).toEqual([{ path: 'team/hooky', backend: null }])
  })

  it('a refusal arriving after more edits still shows, and stays until dismissed', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    let refuse: (e: unknown) => void = () => {}
    answer('preset.save', () => new Promise((_, reject) => (refuse = reject)))
    await mount()
    fireEvent.click(screen.getByRole('button', { name: 'Remove alpha' }))
    fireEvent.click(saveButton())
    fireEvent.click(screen.getByRole('button', { name: 'Remove rules.md' }))
    await act(async () => refuse(new Error('connection lost')))
    await advance()
    expect(screen.getByRole('alert').textContent).toBe('Last save failed: connection lost')
    fireEvent.click(screen.getByRole('button', { name: 'Remove hooky' }))
    expect(screen.getByRole('alert').textContent).toBe('Last save failed: connection lost')
    fireEvent.click(screen.getByRole('button', { name: 'Dismiss' }))
    expect(screen.queryByRole('alert')).toBeNull()
  })

  it('the failure line goes with the next successful save', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    answer('preset.save', new Error('connection lost'))
    await mount()
    fireEvent.click(screen.getByRole('button', { name: 'Remove alpha' }))
    fireEvent.click(saveButton())
    await advance()
    expect(screen.getByRole('alert').textContent).toBe('Last save failed: connection lost')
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

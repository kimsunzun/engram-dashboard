import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const daemon = vi.hoisted(() => ({
  busCommand: vi.fn(async (_name: string, _args: unknown): Promise<unknown> => ({})),
  answers: new Map<string, unknown>(),
}))
vi.mock('../../api/clientFactory', () => ({
  agentClient: { busCommand: (name: string, args: unknown) => daemon.busCommand(name, args) },
}))

import type { PresetGetOk, ProblemRow } from '../../api/busTypes'
import { installKeybindings } from '../../commands/keybindings'
import { __resetRegistryForTest } from '../../commands/registry'
import { clearLibraryQueriesForTest, LibraryQueryProvider } from '../../slots/library/libraryQueries'
import PresetEditor, { PRESET_CHECK_DELAY_MS, ROW_FLASH_MS, type PresetEditorProps } from './PresetEditor'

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
function savedAs(args: { path: string; folders: string[] } & Record<string, { path: string; backend?: string | null }[]>) {
  const rows = (list: { path: string; backend?: string | null }[]) => list.map((e, i) => ({ ...e, line: i + 1 }))
  return preset(args.path, {
    presets: rows(args.presets),
    instructions: rows(args.instructions),
    skills: rows(args.skills),
    hooks: rows(args.hooks),
    settings: rows(args.settings),
    folders: args.folders.map((path, i) => ({ path, line: i + 1, status: 'ok' })),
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
      <PresetEditor path={ROOT} {...props} />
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
    expect(row('D:/docs')).toBeTruthy()
    expect(unsaved()).toBeNull()
    expect(saveButton().disabled).toBe(true)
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

  it('Save writes the whole draft with hooks and folders; the ● clears, and an undo past the save brings it back', async () => {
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
          hooks: [{ path: 'team/hooky', backend: null }],
          settings: [{ path: 'team/s.yaml' }],
          folders: ['D:/docs'],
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

  it('a refused save keeps the draft and says why at the button', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    answer('preset.save', new Error('connection lost'))
    await mount()
    fireEvent.click(screen.getByRole('button', { name: 'Remove alpha' }))
    fireEvent.click(saveButton())
    await advance()
    expect(screen.getByRole('alert').textContent).toBe('Not saved: connection lost')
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
        <PresetEditor path="built-in/default" readOnly />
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
          hooks: [{ path: 'team/hooky', backend: null }],
          settings: [{ path: 'team/s.yaml' }],
          folders: ['D:/docs'],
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
    expect(calls('preset.get').map(([, a]) => (a as { path: string }).path)).toEqual([ROOT, 'team/inner.yaml'])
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
})

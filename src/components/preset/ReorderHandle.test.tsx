import { installFakeDraftShell, removeFakeDraftShell, type FakeDraftShell } from '../../api/testing/fakeDraftShell'
import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import type { ReactNode } from 'react'
import { Tree } from 'react-arborist'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const daemon = vi.hoisted(() => ({
  busCommand: vi.fn(async (_name: string, _args: unknown): Promise<unknown> => ({})),
  answers: new Map<string, unknown>(),
}))
vi.mock('../../api/clientFactory', () => ({
  agentClient: { busCommand: (name: string, args: unknown) => daemon.busCommand(name, args) },
}))

import type { PresetGetOk } from '../../api/busTypes'
import { __resetRegistryForTest } from '../../commands/registry'
import { clearLibraryQueriesForTest, LibraryQueryProvider } from '../../slots/library/libraryQueries'
import PresetEditor, { type PresetEditorProps } from './PresetEditor'
import { untilDrawn } from './testing/untilDrawn'
import { longPress, mainPointer } from '../../device/testing/finger'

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

/** Answers by `name path`, else by `name`; a function answer gets the args, an Error answer is thrown. */
function answer(key: string, value: unknown) {
  daemon.answers.set(key, value)
}

const calls = (name: string) => daemon.busCommand.mock.calls.filter(([n]) => n === name)

/** Runs every timer and promise due within `ms` of virtual time, inside act. */
async function advance(ms = 0) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms)
  })
}

const row = (name: string) => screen.getByRole('listitem', { name })
const names = (list: string) =>
  within(screen.getByRole('list', { name: list }))
    .getAllByRole('listitem')
    .map(r => r.getAttribute('aria-label'))
const unsaved = () => screen.queryByLabelText('Unsaved changes')

function installDaemon() {
  daemon.answers.clear()
  daemon.busCommand.mockReset()
  daemon.busCommand.mockImplementation(async (name, args) => {
    const path = (args as { path?: string }).path
    const value = daemon.answers.has(`${name} ${path}`) ? daemon.answers.get(`${name} ${path}`) : daemon.answers.get(name)
    if (value === undefined) throw new Error(`unexpected ${name} ${path}`)
    if (value instanceof Error) throw value
    return typeof value === 'function' ? (value as (a: unknown) => unknown)(args) : value
  })
}

const VIEW = preset(ROOT, {
  presets: [{ path: 'team/inner.yaml', line: 1 }],
  instructions: [
    { path: 'team/a.md', line: 2 },
    { path: 'team/b.md', line: 3 },
    { path: 'team/c.md', line: 4 },
  ],
  skills: [
    { path: 'team/s1', line: 5 },
    { path: 'team/s2', line: 6 },
  ],
  hooks: [
    { path: 'team/h1', line: 7 },
    { path: 'team/h2', line: 8 },
  ],
  settings: [{ path: 'team/x.yaml', line: 9 }],
  folders: [
    { path: 'D:/f1', line: 10, status: 'ok' },
    { path: 'D:/f2', line: 11, status: 'ok' },
  ],
})

const INNER = preset('team/inner.yaml', { instructions: [{ path: 'team/n.md', line: 1 }] })

async function mount(props: Partial<PresetEditorProps> = {}, beside: ReactNode = null) {
  const rendered = render(
    <LibraryQueryProvider>
      {beside}
      <PresetEditor target={{ kind: 'preset', path: ROOT }} {...props} />
    </LibraryQueryProvider>,
  )
  await untilDrawn(advance)
  return rendered
}

const handleOf = (name: string) => row(name).querySelector<HTMLElement>('[data-reorder-index]')

/** jsdom has no DataTransfer; the HTML5 backend needs only these members of it. */
function dataTransfer() {
  return { types: [] as string[], setData: vi.fn(), getData: () => '', dropEffect: 'none', effectAllowed: 'all' }
}

/** One whole HTML5 drag from `source` onto `target`; the result says whether the browser would have started it. */
function dragOnto(source: HTMLElement, target: HTMLElement): boolean {
  const transfer = dataTransfer()
  const started = fireEvent.dragStart(source, { dataTransfer: transfer })
  fireEvent.dragEnter(target, { dataTransfer: transfer })
  fireEvent.dragOver(target, { dataTransfer: transfer })
  fireEvent.drop(target, { dataTransfer: transfer })
  fireEvent.dragEnd(source, { dataTransfer: transfer })
  return started
}

let shell: FakeDraftShell

beforeEach(() => {
  // ADR-0525: the shell saves — the fake sends the lists that differ from the baseline as the daemon's preset.save.
  shell = installFakeDraftShell()
  shell.save = async (path, fields) => {
    await daemon.busCommand('preset.save', { path, ...fields })
    return 'saved'
  }
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
  __resetRegistryForTest()
  Element.prototype.scrollIntoView = vi.fn()
  installDaemon()
  answer(`preset.get ${ROOT}`, VIEW)
  answer('preset.get team/inner.yaml', INNER)
  answer('preset.check', { save_refuses: false, folders: [], conflicts: [], problems: [] })
  answer('library.status', { daemon_id: 'd', mounts: [], config: '', suggested_new: '', root_generation: 1 })
})

afterEach(() => {
  removeFakeDraftShell()
  cleanup()
  clearLibraryQueriesForTest()
  vi.useRealTimers()
})

describe('ReorderHandle — where ⋮⋮ is drawn', () => {
  it('draws ⋮⋮ on the rows of presets, instructions, hooks, settings and folders, and none on skills', async () => {
    await mount()
    for (const name of ['inner.yaml', 'a.md', 'b.md', 'h1', 'x.yaml', 'D:\\f1']) expect(handleOf(name), name).not.toBeNull()
    for (const name of ['s1', 's2']) expect(handleOf(name), name).toBeNull()
  })

  it('draws none on the rows inside an expanded preset or in a read-only editor', async () => {
    await mount()
    fireEvent.click(row('inner.yaml'))
    await advance()
    expect(handleOf('n.md')).toBeNull()
    cleanup()
    await mount({ readOnly: true })
    expect(document.querySelector('[data-reorder-index]')).toBeNull()
  })
})

describe('ReorderHandle — Alt+↑ / Alt+↓ on a focused row', () => {
  it('Alt+↓ moves the row one place down as one undo step and keeps the focus on it; Save sends the new order', async () => {
    answer('preset.save', (args: { path: string }) => preset(args.path))
    await mount()
    row('a.md').focus()
    fireEvent.keyDown(row('a.md'), { key: 'ArrowDown', altKey: true })
    expect(names('Instructions')).toEqual(['b.md', 'a.md', 'c.md'])
    expect(document.activeElement).toBe(row('a.md'))
    expect(unsaved()).not.toBeNull()
    fireEvent.keyDown(row('a.md'), { key: 'ArrowUp', altKey: true })
    expect(names('Instructions')).toEqual(['a.md', 'b.md', 'c.md'])
    fireEvent.click(screen.getByRole('button', { name: 'Undo (Ctrl+Z)' }))
    expect(names('Instructions')).toEqual(['b.md', 'a.md', 'c.md'])
    fireEvent.click(screen.getByRole('button', { name: 'Save' }))
    await advance()
    expect((calls('preset.save')[0][1] as { instructions: unknown }).instructions).toEqual([
      { path: 'team/b.md', harness: null },
      { path: 'team/a.md', harness: null },
      { path: 'team/c.md', harness: null },
    ])
  })

  it('a key on an element inside the row (its tag chip) moves the row too', async () => {
    await mount()
    const chip = within(row('h2')).getByRole('button', { name: 'Harness tag of h2: Common' })
    fireEvent.keyDown(chip, { key: 'ArrowUp', altKey: true })
    expect(names('Hooks')).toEqual(['h2', 'h1'])
  })

  it('nothing moves past an end, on a plain or Ctrl+Alt arrow, or on a skill row', async () => {
    await mount()
    fireEvent.keyDown(row('a.md'), { key: 'ArrowUp', altKey: true })
    fireEvent.keyDown(row('c.md'), { key: 'ArrowDown', altKey: true })
    fireEvent.keyDown(row('b.md'), { key: 'ArrowDown' })
    fireEvent.keyDown(row('b.md'), { key: 'ArrowDown', altKey: true, ctrlKey: true })
    fireEvent.keyDown(row('s1'), { key: 'ArrowDown', altKey: true })
    expect(names('Instructions')).toEqual(['a.md', 'b.md', 'c.md'])
    expect(names('Skills')).toEqual(['s1', 's2'])
    expect(unsaved()).toBeNull()
  })
})

describe('Move up and Move down in the row menu, where a finger does not drag', () => {
  afterEach(() => {
    vi.unstubAllGlobals()
  })
  const item = (name: string) => screen.queryByRole('menuitem', { name })

  it('move the row one place and keep the focus on it, also on a folder row, which has no menu otherwise', async () => {
    mainPointer('finger')
    await mount()
    longPress(row('b.md'))
    fireEvent.click(item('Move up')!)
    await advance()
    expect(names('Instructions')).toEqual(['b.md', 'a.md', 'c.md'])
    expect(document.activeElement).toBe(row('b.md'))
    longPress(row('D:\\f1'))
    expect(screen.getAllByRole('menuitem').map(el => el.textContent)).toEqual(['Move up', 'Move down'])
    fireEvent.click(item('Move down')!)
    await advance()
    expect(names('Folders')).toEqual(['D:\\f2', 'D:\\f1'])
  })

  it('are off at the end of the list, and absent on a skill, on a row of an expanded preset and in a read-only editor', async () => {
    mainPointer('finger')
    await mount()
    longPress(row('a.md'))
    expect(item('Move up')!.getAttribute('aria-disabled')).toBe('true')
    expect(item('Move down')!.getAttribute('aria-disabled')).toBeNull()
    longPress(row('s1'))
    expect(item('Show in reference graph')).not.toBeNull()
    expect(item('Move up')).toBeNull()
    fireEvent.click(row('inner.yaml'))
    await advance()
    longPress(row('n.md'))
    expect(item('Move up')).toBeNull()
    cleanup()
    await mount({ readOnly: true })
    longPress(row('b.md'))
    expect(item('Show in reference graph')).not.toBeNull()
    expect(item('Move up')).toBeNull()
  })

  it('move the row the menu was opened on, wherever the list has it by now, and nothing once it is gone', async () => {
    mainPointer('finger')
    await mount()
    /** Another window orders the draft so. */
    const ordered = async (...files: string[]) => {
      const { daemonId, path, baseline, baseRev, current, rev } = shell.entry('d', ROOT)!
      const next = { ...current, instructions: files.map(name => ({ path: `team/${name}`, harness: null })) }
      Object.assign(shell.entry('d', ROOT)!, { current: next, rev: rev + 1 })
      const state = { rev: rev + 1, current: next, baseline, base_rev: baseRev, dirty: true, saving: false, baseline_unknown: false }
      shell.emit('preset-draft:updated', { daemon_id: daemonId, path, ...state, map: null })
      await advance()
      expect(names('Instructions')).toEqual(files)
    }
    longPress(row('a.md'))
    await ordered('b.md', 'a.md', 'c.md')
    fireEvent.click(item('Move down')!)
    await advance()
    expect(names('Instructions')).toEqual(['b.md', 'c.md', 'a.md'])
    // Longer by then: the end is the list's own now.
    longPress(row('c.md'))
    await ordered('b.md', 'a.md', 'c.md', 'd.md')
    fireEvent.click(item('Move down')!)
    await advance()
    expect(names('Instructions')).toEqual(['b.md', 'a.md', 'd.md', 'c.md'])
    longPress(row('a.md'))
    await ordered('b.md', 'c.md')
    fireEvent.click(item('Move down')!)
    await advance()
    expect(names('Instructions')).toEqual(['b.md', 'c.md'])
  })

  it('are not in the menu with a mouse', async () => {
    mainPointer('mouse')
    await mount()
    fireEvent.contextMenu(row('b.md'))
    expect(item('Show in reference graph')).not.toBeNull()
    expect(item('Move up')).toBeNull()
  })
})

describe('ReorderHandle — drag and drop', () => {
  // react-arborist mounts react-dnd's per-window manager with an HTML5 backend listening on the window — as the library tree does.
  const libraryTree = <Tree data={[{ id: 'one', name: 'one' }]} width={200} height={100} />

  it('beside the library tree (a window-wide drag backend), a drag starts and a drop puts the row in the place of the target', async () => {
    await mount({}, libraryTree)
    const backendOn = (el: object) => (el as { __isReactDndBackendSetUp?: boolean }).__isReactDndBackendSetUp
    // Two backends: the tree's on the window, the editor's on its own scope element.
    expect(backendOn(window)).toBe(true)
    expect(backendOn(screen.getByRole('list', { name: 'Instructions' }).closest('[style="display: contents;"]')!)).toBe(true)
    expect(dragOnto(handleOf('a.md')!, row('c.md'))).toBe(true)
    expect(names('Instructions')).toEqual(['b.md', 'c.md', 'a.md'])
    expect(unsaved()).not.toBeNull()
    expect(dragOnto(handleOf('a.md')!, row('b.md'))).toBe(true)
    expect(names('Instructions')).toEqual(['a.md', 'b.md', 'c.md'])
  })

  it('shows the drop line on the edge where the row will land while it is over the target', async () => {
    await mount()
    const transfer = dataTransfer()
    const source = handleOf('a.md')!
    fireEvent.dragStart(source, { dataTransfer: transfer })
    fireEvent.dragEnter(row('c.md'), { dataTransfer: transfer })
    expect(row('c.md').style.boxShadow).toBe('inset 0 -2px 0 var(--accent)')
    fireEvent.drop(row('c.md'), { dataTransfer: transfer })
    fireEvent.dragEnd(source, { dataTransfer: transfer })
    expect(names('Instructions')).toEqual(['b.md', 'c.md', 'a.md'])
    for (const name of ['a.md', 'b.md', 'c.md']) expect(row(name).style.boxShadow, name).toBe('')
  })

  it('a row of another section is no drop target', async () => {
    await mount()
    dragOnto(handleOf('h1')!, row('b.md'))
    expect(names('Hooks')).toEqual(['h1', 'h2'])
    expect(names('Instructions')).toEqual(['a.md', 'b.md', 'c.md'])
    expect(unsaved()).toBeNull()
  })
})

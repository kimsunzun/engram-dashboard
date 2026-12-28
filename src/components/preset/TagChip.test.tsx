import { installFakeDraftShell, removeFakeDraftShell } from '../../api/testing/fakeDraftShell'
import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const daemon = vi.hoisted(() => ({
  busCommand: vi.fn(async (_name: string, _args: unknown): Promise<unknown> => ({})),
  answers: new Map<string, unknown>(),
}))
vi.mock('../../api/clientFactory', () => ({
  agentClient: { busCommand: (name: string, args: unknown) => daemon.busCommand(name, args) },
}))

import type { PresetGetOk } from '../../api/busTypes'
import { installKeybindings } from '../../commands/keybindings'
import { __resetRegistryForTest } from '../../commands/registry'
import { clearLibraryQueriesForTest, LibraryQueryProvider } from '../../slots/library/libraryQueries'
import { pressButton } from '../ui/testing/pressButton'
import PresetEditor, { type PresetEditorProps } from './PresetEditor'
import { untilDrawn } from './testing/untilDrawn'
import { tagMenuItems } from './TagChip'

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
  instructions: [{ path: 'team/rules.md', line: 2 }],
  skills: [{ path: 'team/zeta', harness: 'codex', line: 3 }],
  hooks: [
    { path: 'team/hooky', harness: 'gemini', line: 4 },
    { path: 'team/hook2', line: 5 },
  ],
  settings: [{ path: 'team/s.yaml', line: 5 }],
})

const INNER = preset('team/inner.yaml', { instructions: [{ path: 'team/n.md', harness: 'claude', line: 1 }] })

async function mount(props: Partial<PresetEditorProps> = {}) {
  render(
    <LibraryQueryProvider>
      <PresetEditor target={{ kind: 'preset', path: ROOT }} {...props} />
    </LibraryQueryProvider>,
  )
  await untilDrawn(advance)
}

const chip = (name: string, tag: string) => within(row(name)).getByRole('button', { name: `Harness tag of ${name}: ${tag}` })
const menuRows = () =>
  [...document.querySelectorAll('[data-tag-menu-item]')].map(r => `${r.getAttribute('aria-checked') === 'true' ? '✓' : ''}${(r.textContent ?? '').replace('✓', '').trim()}`)

beforeEach(() => {
  // ADR-0525: the shell saves — the fake sends the lists that differ from the baseline as the daemon's preset.save.
  installFakeDraftShell().save = async (path, fields) => {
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
  answer('preset.harnessTags', { tags: ['claude', 'codex'] })
  answer('preset.save', (args: { path: string }) => preset(args.path))
  answer('library.status', { daemon_id: 'd', mounts: [], config: '', suggested_new: '', root_generation: 1 })
})

afterEach(() => {
  removeFakeDraftShell()
  cleanup()
  clearLibraryQueriesForTest()
  vi.useRealTimers()
})

describe('TagChip — the chip on instruction, skill and hook rows', () => {
  it('a press lists Common and the words preset.harnessTags offers, the row\'s own checked, and does not select the row', async () => {
    await mount()
    expect(calls('preset.harnessTags')).toEqual([])
    fireEvent.click(chip('zeta', 'codex'))
    await advance()
    expect(calls('preset.harnessTags')).toEqual([['preset.harnessTags', {}]])
    expect(menuRows()).toEqual(['Common', 'claude', '✓codex'])
    expect(row('zeta').hasAttribute('data-selected')).toBe(false)
  })

  it('a second press on the chip closes its menu', async () => {
    await mount()
    pressButton(chip('zeta', 'codex'))
    await advance()
    expect(chip('zeta', 'codex').getAttribute('aria-expanded')).toBe('true')
    pressButton(chip('zeta', 'codex'))
    expect([screen.queryByRole('menu'), chip('zeta', 'codex').getAttribute('aria-expanded')]).toEqual([null, 'false'])
    pressButton(chip('zeta', 'codex'))
    expect(screen.queryByRole('menu')).not.toBeNull()
  })

  it('a pick is a draft edit: the chip shows it, ● appears, and Save sends the tag', async () => {
    await mount()
    fireEvent.click(chip('zeta', 'codex'))
    await advance()
    fireEvent.click(screen.getByRole('menuitemcheckbox', { name: 'claude' }))
    expect(screen.queryByRole('menu')).toBeNull()
    expect(chip('zeta', 'claude')).toBeTruthy()
    expect(unsaved()).not.toBeNull()
    fireEvent.click(chip('rules.md', 'Common'))
    await advance()
    fireEvent.click(screen.getByRole('menuitemcheckbox', { name: 'codex' }))
    fireEvent.click(screen.getByRole('button', { name: 'Save' }))
    await advance()
    const sent = calls('preset.save')[0][1] as { instructions: unknown; skills: unknown }
    expect(sent.instructions).toEqual([{ path: 'team/rules.md', harness: 'codex' }])
    expect(sent.skills).toEqual([{ path: 'team/zeta', harness: 'claude' }])
  })

  it('Common takes the tag off; an undo puts it back', async () => {
    await mount()
    fireEvent.click(chip('zeta', 'codex'))
    await advance()
    fireEvent.click(screen.getByRole('menuitemcheckbox', { name: 'Common' }))
    expect(chip('zeta', 'Common')).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Undo (Ctrl+Z)' }))
    expect(chip('zeta', 'codex')).toBeTruthy()
    expect(unsaved()).toBeNull()
  })

  it('with no room below the chip, its menu opens above the chip, clear of it, at its left edge', async () => {
    await mount()
    const button = chip('zeta', 'codex')
    const bottom = window.innerHeight
    const rects = vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
      if (this.getAttribute('role') === 'menu') return new DOMRect(0, 0, 150, 100)
      return this === button ? new DOMRect(40, bottom - 30, 50, 20) : new DOMRect(0, 0, 300, bottom)
    })
    try {
      fireEvent.click(button)
      const box = document.querySelector<HTMLElement>('[role="menu"]')!
      expect(parseFloat(box.style.top) + 100).toBeLessThanOrEqual(bottom - 30)
      expect(box.style.left).toBe('40px')
    } finally {
      rects.mockRestore()
    }
  })

  it('a word the daemon no longer offers stays listed, checked, on its own row', async () => {
    await mount()
    fireEvent.click(chip('hooky', 'gemini'))
    await advance()
    expect(menuRows()).toEqual(['Common', 'claude', 'codex', '✓gemini'])
  })

  it('a refused read shows why in the menu, with nothing to pick', async () => {
    answer('preset.harnessTags', new Error('connection lost'))
    await mount()
    fireEvent.click(chip('zeta', 'codex'))
    await advance()
    expect(menuRows()).toEqual(['The harness tags could not be read: connection lost'])
    expect(screen.getByRole('menuitem').getAttribute('aria-disabled')).toBe('true')
  })

  it('presets and settings rows carry no chip', async () => {
    await mount()
    for (const name of ['inner.yaml', 's.yaml']) {
      expect(within(row(name)).queryByRole('button', { name: /^Harness tag/ }), name).toBeNull()
    }
  })

  it('rows inside an expanded preset and a read-only editor show a set tag as plain text, and a common one not at all', async () => {
    await mount()
    fireEvent.click(row('inner.yaml'))
    await advance()
    expect(within(row('n.md')).queryByRole('button', { name: /^Harness tag/ })).toBeNull()
    expect(row('n.md').textContent).toContain('claude')
    cleanup()
    await mount({ readOnly: true })
    expect(screen.queryByRole('button', { name: /^Harness tag/ })).toBeNull()
    expect(row('zeta').textContent).toContain('codex')
    expect(row('rules.md').textContent).not.toContain('Common')
  })
})

describe('TagChip — closing its menu and the focus', () => {
  /** The menu takes the focus as soon as it is shown; a frame later everything it did has settled. */
  async function nextFrame() {
    await act(async () => {
      await new Promise(resolve => requestAnimationFrame(() => resolve(null)))
    })
  }
  const press = (key: string, more: Record<string, unknown> = {}) => fireEvent.keyDown(document.activeElement!, { key, ...more })

  it('a pick by keyboard closes the menu onto the chip, and Ctrl+Z right after undoes it', async () => {
    const dispose = installKeybindings()
    try {
      await mount()
      chip('zeta', 'codex').focus()
      fireEvent.click(chip('zeta', 'codex'))
      await advance()
      await nextFrame()
      expect(document.activeElement?.getAttribute('role')).toBe('menu')
      press('ArrowDown')
      press('ArrowDown')
      press('Enter')
      expect(screen.queryByRole('menu')).toBeNull()
      expect(document.activeElement).toBe(chip('zeta', 'claude'))
      press('z', { ctrlKey: true })
      expect(chip('zeta', 'codex')).toBeTruthy()
    } finally {
      dispose()
    }
  })

  it('Esc closes the menu onto the chip without a change', async () => {
    await mount()
    chip('zeta', 'codex').focus()
    fireEvent.click(chip('zeta', 'codex'))
    await advance()
    await nextFrame()
    press('Escape')
    expect(screen.queryByRole('menu')).toBeNull()
    expect(document.activeElement).toBe(chip('zeta', 'codex'))
    expect(unsaved()).toBeNull()
  })

  it('a move of the row while its menu is open closes the menu — a pick would set the tag of the row that moved in', async () => {
    await mount()
    const button = chip('hooky', 'gemini')
    button.focus()
    fireEvent.click(button)
    await advance()
    expect(screen.queryByRole('menu')).not.toBeNull()
    fireEvent.keyDown(button, { key: 'ArrowDown', altKey: true })
    expect(within(screen.getByRole('list', { name: 'Hooks' })).getAllByRole('listitem').map(r => r.getAttribute('aria-label'))).toEqual([
      'hook2',
      'hooky',
    ])
    expect(screen.queryByRole('menu')).toBeNull()
  })
})

describe('tagMenuItems', () => {
  it('shows a loading row until the words arrive', () => {
    expect(tagMenuItems(null, { data: undefined, error: null }, () => {}).map(i => [i.label, i.disabled])).toEqual([
      ['Loading…', true],
    ])
  })
})

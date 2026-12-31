import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { LibraryStatusOk } from '../../../api/busTypes'
import { BusCommandError } from '../../../api/agentClient'
import { installFakeDraftShell, removeFakeDraftShell } from '../../../api/testing/fakeDraftShell'
import { CommandFailure } from '../../../commands/registry'
import { MODAL_GUARD_MS } from '../../../components/ui/Modal'
import { pressButton } from '../../../components/ui/testing/pressButton'

// ── The shell: the folder picker ──
const shell = vi.hoisted(() => ({ invoke: vi.fn(async (_cmd: string, _args?: unknown): Promise<unknown> => null) }))
vi.mock('@tauri-apps/api/core', () => ({ invoke: (cmd: string, args?: unknown) => shell.invoke(cmd, args) }))

// ── The daemon: library.folders and the mount commands ──
const daemon = vi.hoisted(() => ({
  busCommand: vi.fn(async (_name: string, _args: unknown): Promise<unknown> => ({})),
  folders: [] as unknown[],
}))
vi.mock('../../../api/clientFactory', () => ({
  agentClient: { busCommand: (name: string, args: unknown) => daemon.busCommand(name, args) },
}))
vi.mock('../../../api/confirmHidden', () => ({ isConfirmHidden: () => false, hideConfirm: vi.fn() }))
const graph = vi.hoisted(() => ({ show: vi.fn(async (_target: unknown): Promise<void> => {}) }))
vi.mock('../../../commands/referenceGraphCommands', async importOriginal => ({
  ...(await importOriginal<typeof import('../../../commands/referenceGraphCommands')>()),
  showInReferenceGraph: (target: unknown) => graph.show(target),
}))

import { clearLibraryQueriesForTest, LibraryQueryProvider, type LibraryQuery } from '../libraryQueries'
import type { LibraryActions } from '../libraryActions'
import { refreshLibraryViewStates, resetLibraryViewStoreForTest, type LibraryViewState } from '../libraryViewStore'
import LibraryTreePane from './LibraryTreePane'
import type { MountStatusRow } from './treeModel'

function mount(name: string, extra: Partial<MountStatusRow> = {}): MountStatusRow {
  return { name, path: `C:/lib/${name}`, default: false, builtin: false, writable: true, state: 'ok', ...extra }
}
const builtin = mount('built-in', { builtin: true, writable: true, path: 'C:/app/built-in' })

function statusOf(mounts: MountStatusRow[]): LibraryQuery<LibraryStatusOk> {
  return {
    data: { daemon_id: 'd', mounts, config: 'ok', suggested_new: '', root_generation: 1n },
    error: null,
    isPending: false,
    isFetching: false,
  }
}

function viewOf(extra: Partial<LibraryViewState> = {}): LibraryViewState {
  return {
    folder: null,
    selection: [],
    selection_kinds: [],
    expanded: [],
    show_builtin: true,
    widths: [],
    sort_column: null,
    sort_descending: false,
    filter: [],
    locked: null,
    ...extra,
  }
}

function fakeActions(): LibraryActions & { [K in keyof LibraryActions]: ReturnType<typeof vi.fn> } {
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

let actions = fakeActions()

/** In a slot as the app has it: `LibrarySlot`'s root takes the focus nothing else in the slot can. */
function pane(view: LibraryViewState, mounts: MountStatusRow[]) {
  return (
    <div className="engram-slot-frame" data-slot-id="s1">
      <div tabIndex={-1}>
        <LibraryQueryProvider>
          <LibraryTreePane number={2} view={view} status={statusOf(mounts)} actions={actions} />
        </LibraryQueryProvider>
      </div>
    </div>
  )
}

const rowIds = () => [...document.querySelectorAll('[data-library-tree-row]')].map(r => r.getAttribute('data-library-tree-row'))
const row = (id: string) => document.querySelector(`[data-library-tree-row="${id}"]`) as HTMLElement
const menuItem = (id: string) => document.querySelector(`[data-library-tree-menu-item="${id}"]`) as HTMLElement | null
const menuIds = () => [...document.querySelectorAll('[data-library-tree-menu-item]')].map(r => r.getAttribute('data-library-tree-menu-item'))
async function toggle(id: string) {
  const handle = await waitFor(() => {
    const el = row(id).querySelector('[data-library-tree-toggle]')
    expect(el).toBeTruthy()
    return el as HTMLElement
  })
  fireEvent.click(handle)
}
const busCalls = (name: string) => daemon.busCommand.mock.calls.filter(([n]) => n === name).map(([, args]) => args)

async function shown(view: LibraryViewState, mounts: MountStatusRow[], first: string) {
  const out = render(pane(view, mounts))
  await waitFor(() => expect(row(first)).toBeTruthy())
  return out
}

beforeEach(() => {
  resetLibraryViewStoreForTest()
  actions = fakeActions()
  daemon.folders = []
  daemon.busCommand.mockReset()
  daemon.busCommand.mockImplementation(async name => {
    if (name === 'library.folders') return { folders: daemon.folders, unavailable: [] }
    if (name === 'library.refresh') return { changed: 0, problems: [], no_kind: [], skipped_links: [], errors: [] }
    return {}
  })
  shell.invoke.mockReset()
  shell.invoke.mockResolvedValue(null)
})

afterEach(() => {
  cleanup()
  clearLibraryQueriesForTest()
  vi.useRealTimers()
})

describe('LibraryTreePane — mounts and their states (PRD R8 · R43)', () => {
  // The shell rejects a command it could not send with bare text, no `Error`.
  it('a read that did not get out says why', async () => {
    daemon.busCommand.mockRejectedValue('not connected')
    render(pane(viewOf({}), []))
    await waitFor(() => expect(document.body.textContent).toContain('The folders could not be read: not connected'))
  })

  it('lists the user mounts, then the built-in last with its own row, whatever order the daemon answers', async () => {
    await shown(viewOf(), [builtin, mount('team'), mount('mine')], 'team')
    expect(rowIds()).toEqual(['team', 'mine', 'built-in'])
    expect(document.querySelector('[data-library-tree] [role="separator"]')).toBeNull()
  })

  it('the box of the tree that scrolls says that its bar hides (ADR-0602)', async () => {
    await shown(viewOf(), [mount('team')], 'team')
    expect(document.querySelector('[role="tree"] > div')!.classList.contains('engram-scrollbar-hides')).toBe(true)
  })

  it('a mount that cannot be used stays, with ⚠, its short label and the reason as tooltip', async () => {
    await shown(viewOf(), [mount('gone', { state: 'missing', state_why: 'C:/lib/gone: not found' }), mount('far', { state: 'unreadable' })], 'gone')
    expect(row('gone').textContent).toContain('⚠ (missing)')
    expect(row('gone').title).toBe('C:/lib/gone: not found')
    expect(row('gone').style.color).toBe('var(--cue-warning)')
    expect(row('far').textContent).toContain('⚠ (unreadable)')
    expect(row('far').title).toBe('')
  })

  it('a healthy mount shows no cue and its folder as tooltip', async () => {
    await shown(viewOf(), [mount('team')], 'team')
    expect(row('team').querySelector('[data-library-mount-cue]')).toBeNull()
    expect(row('team').title).toBe('C:/lib/team')
  })

  it('with no user mount: "No folders added." and Add folder…, the built-in still listed', async () => {
    await shown(viewOf(), [builtin], 'built-in')
    expect(screen.getByText('No folders added.')).toBeTruthy()
    expect(screen.getAllByRole('button', { name: 'Add folder…' })).toHaveLength(2)
  })

  it('a number that hides the built-in does not list it', async () => {
    await shown(viewOf({ show_builtin: false }), [builtin, mount('team')], 'team')
    expect(rowIds()).toEqual(['team'])
  })
})

describe('LibraryTreePane — the shown folder while the focus is elsewhere (C11 · R10)', () => {
  it('draws the shown folder with the active fill while the tree holds the focus, and the inactive fill otherwise', async () => {
    daemon.folders = [{ path: 'team/rules', name: 'rules', skill: false, hook: false }]
    await shown(viewOf({ expanded: ['team'], folder: 'team/rules' }), [mount('team')], 'team/rules')
    const look = (id = 'team/rules') => [...row(id).classList].filter(name => name.startsWith('row-selected'))
    expect(look()).toEqual(['row-selected-inactive'])
    act(() => (document.querySelector('[role="tree"]') as HTMLElement).focus())
    expect(look()).toEqual(['row-selected'])
    act(() => (document.activeElement as HTMLElement).blur())
    expect(look()).toEqual(['row-selected-inactive'])
    expect(look('team')).toEqual([])
    // An inline background would beat the look's stylesheet rule.
    expect(row('team/rules').style.background).toBe('')
  })

  it('while a row menu is open the focus is in the menu, so the shown folder has the inactive fill; Esc gives the tree the focus and the active fill back', async () => {
    daemon.folders = [{ path: 'team/rules', name: 'rules', skill: false, hook: false }]
    await shown(viewOf({ expanded: ['team'], folder: 'team/rules' }), [mount('team')], 'team/rules')
    const look = () => [...row('team/rules').classList].filter(name => name.startsWith('row-selected'))
    act(() => (document.querySelector('[role="tree"]') as HTMLElement).focus())
    expect(look()).toEqual(['row-selected'])
    fireEvent.click(screen.getByRole('button', { name: 'More actions for “rules”' }))
    const menu = document.querySelector<HTMLElement>('[role="menu"]')!
    await waitFor(() => expect(document.activeElement).toBe(menu))
    expect(look()).toEqual(['row-selected-inactive'])
    fireEvent.keyDown(menu, { key: 'Escape' })
    const item = row('team/rules').closest<HTMLElement>('[role="treeitem"]')!
    expect(document.activeElement).toBe(item)
    expect(look()).toEqual(['row-selected'])
    // The same for a menu opened from the focused row itself, which gets the focus straight back.
    fireEvent.contextMenu(row('team/rules'))
    await waitFor(() => expect(document.activeElement?.getAttribute('role')).toBe('menu'))
    expect(look()).toEqual(['row-selected-inactive'])
    fireEvent.keyDown(document.activeElement!, { key: 'Escape' })
    expect(document.activeElement).toBe(item)
    expect(look()).toEqual(['row-selected'])
  })
})

describe('LibraryTreePane — folders, navigation and expansion', () => {
  it('pressing a row shows that folder — the shell is told, the highlight waits for its notice', async () => {
    daemon.folders = [{ path: 'team/rules', name: 'rules', skill: false, hook: false }]
    const view = viewOf({ expanded: ['team'] })
    const { rerender } = await shown(view, [mount('team')], 'team/rules')
    fireEvent.click(row('team/rules'))
    expect(actions.navigate).toHaveBeenCalledWith('team/rules')
    expect(row('team/rules').getAttribute('data-selected')).toBe('false')
    rerender(pane({ ...view, folder: 'team/rules' }, [mount('team')]))
    expect(row('team/rules').getAttribute('data-selected')).toBe('true')
  })

  it("opening a folder writes the number's expanded set, and the tree then follows the shell's notice", async () => {
    daemon.folders = [
      { path: 'team/skills', name: 'skills', skill: false, hook: false },
      { path: 'team/skills/s1', name: 's1', skill: true, hook: false },
    ]
    const view = viewOf()
    const { rerender } = await shown(view, [mount('team')], 'team')
    await toggle('team')
    expect(actions.setLayout).toHaveBeenCalledWith({ expanded: ['team'] })
    expect(rowIds()).toEqual(['team', 'team/skills'])
    // The shell's notice brings both open (an LLM opened skills too): the tree follows it, writing nothing more.
    rerender(pane({ ...view, expanded: ['team', 'team/skills'] }, [mount('team')]))
    await waitFor(() => expect(rowIds()).toEqual(['team', 'team/skills', 'team/skills/s1']))
    expect(actions.setLayout).toHaveBeenCalledTimes(1)
    // And closes what the notice closes.
    rerender(pane({ ...view, expanded: [] }, [mount('team')]))
    await waitFor(() => expect(rowIds()).toEqual(['team']))
    expect(actions.setLayout).toHaveBeenCalledTimes(1)
  })

  it('toggles before the notice all go out: each write carries every folder opened so far, and a notice behind them closes none', async () => {
    daemon.folders = [
      { path: 'team/skills', name: 'skills', skill: false, hook: false },
      { path: 'team/skills/s1', name: 's1', skill: true, hook: false },
    ]
    const writes: Array<() => void> = []
    actions.setLayout.mockImplementation(() => new Promise<void>(resolve => writes.push(resolve)))
    const view = viewOf()
    const { rerender } = await shown(view, [mount('team')], 'team')
    await toggle('team')
    await toggle('team/skills')
    expect(actions.setLayout.mock.calls).toEqual([[{ expanded: ['team'] }], [{ expanded: ['team', 'team/skills'] }]])
    // The first write's notice arrives while the second is on its way.
    await act(async () => writes[0]())
    rerender(pane({ ...view, expanded: ['team'] }, [mount('team')]))
    expect(rowIds()).toEqual(['team', 'team/skills', 'team/skills/s1'])
    await act(async () => writes[1]())
    rerender(pane({ ...view, expanded: ['team', 'team/skills'] }, [mount('team')]))
    expect(rowIds()).toEqual(['team', 'team/skills', 'team/skills/s1'])
    expect(actions.setLayout).toHaveBeenCalledTimes(2)
  })

  it('one notice opening nested folders while all are closed opens every level', async () => {
    daemon.folders = [
      { path: 'team/skills', name: 'skills', skill: false, hook: false },
      { path: 'team/skills/s1', name: 's1', skill: false, hook: false },
      { path: 'team/skills/s1/deep', name: 'deep', skill: false, hook: false },
    ]
    const view = viewOf()
    const { rerender } = await shown(view, [mount('team')], 'team')
    await waitFor(() => expect(row('team').querySelector('[data-library-tree-toggle]')).toBeTruthy())
    rerender(pane({ ...view, expanded: ['team', 'team/skills', 'team/skills/s1'] }, [mount('team')]))
    await waitFor(() => expect(rowIds()).toEqual(['team', 'team/skills', 'team/skills/s1', 'team/skills/s1/deep']))
    expect(actions.setLayout).not.toHaveBeenCalled()
  })

  it('a refused expansion write puts the tree back to the set the shell has', async () => {
    daemon.folders = [{ path: 'team/rules', name: 'rules', skill: false, hook: false }]
    let refuse: (e: Error) => void = () => {}
    actions.setLayout.mockImplementationOnce(() => new Promise<void>((_, reject) => (refuse = reject)))
    await shown(viewOf(), [mount('team')], 'team')
    await toggle('team')
    expect(rowIds()).toEqual(['team', 'team/rules'])
    act(() => refuse(new BusCommandError({ code: 'CONFLICT', message: 'too big' })))
    await waitFor(() => expect(screen.getByRole('alert').textContent).toContain('CONFLICT: too big'))
    await waitFor(() => expect(rowIds()).toEqual(['team']))
  })
})

describe('LibraryTreePane — the head (PRD R11 · SD40)', () => {
  it('Refresh refreshes the whole library; its unread places show in the line', async () => {
    daemon.busCommand.mockImplementation(async name => {
      if (name === 'library.folders') return { folders: [], unavailable: [] }
      if (name === 'library.refresh') return { changed: 0, problems: [], no_kind: [], skipped_links: [], errors: [{ path: 'far', why: 'no answer' }] }
      return {}
    })
    await shown(viewOf(), [mount('team')], 'team')
    fireEvent.click(screen.getByRole('button', { name: 'Refresh' }))
    await waitFor(() => expect(screen.getByRole('alert').textContent).toContain('Refresh could not read 1 places.'))
    expect(screen.getByRole('alert').textContent).toContain('far: no answer')
    expect(busCalls('library.refresh')).toEqual([{ folder: null }])
  })

  it('a second press on 「…」 closes its menu, and the button says whether it is open — not while another menu is', async () => {
    await shown(viewOf({}), [mount('team')], 'team')
    const more = screen.getByRole('button', { name: 'More' })
    expect(more.getAttribute('aria-expanded')).toBe('false')
    pressButton(more)
    expect([screen.queryByRole('menu') !== null, more.getAttribute('aria-expanded')]).toEqual([true, 'true'])
    pressButton(more)
    expect([screen.queryByRole('menu'), more.getAttribute('aria-expanded')]).toEqual([null, 'false'])
    pressButton(more)
    expect(screen.queryByRole('menu')).not.toBeNull()
    fireEvent.mouseDown(document.body)
    fireEvent.contextMenu(row('team'))
    expect([screen.queryByRole('menu') !== null, more.getAttribute('aria-expanded')]).toEqual([true, 'false'])
  })

  it('「…」 holds only ☑ Show built-in, which writes show_builtin', async () => {
    await shown(viewOf(), [mount('team'), builtin], 'team')
    fireEvent.click(screen.getByRole('button', { name: 'More' }))
    expect(menuIds()).toEqual(['show-builtin'])
    expect(menuItem('show-builtin')!.getAttribute('aria-checked')).toBe('true')
    fireEvent.click(menuItem('show-builtin')!)
    expect(actions.setLayout).toHaveBeenCalledWith({ show_builtin: false })
  })

  it('「…」 with no room below opens its menu above the button, clear of it', async () => {
    await shown(viewOf(), [mount('team'), builtin], 'team')
    const more = screen.getByRole('button', { name: 'More' })
    const bottom = window.innerHeight
    const rects = vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
      if (this.getAttribute('role') === 'menu') return new DOMRect(0, 0, 150, 100)
      return this === more ? new DOMRect(200, bottom - 30, 20, 20) : new DOMRect(0, 0, 300, bottom)
    })
    fireEvent.click(more)
    const box = document.querySelector<HTMLElement>('[role="menu"]')!
    expect(parseFloat(box.style.top) + 100).toBeLessThanOrEqual(bottom - 30)
    // At the button's left edge, as a row's keyboard menu.
    expect(box.style.left).toBe('200px')
    rects.mockRestore()
  })

  it('pressing the head collapses the tree through the shared id; a collapsed head hides the rows', async () => {
    await shown(viewOf(), [mount('team')], 'team')
    fireEvent.click(screen.getByRole('button', { name: 'Library 2 folders' }))
    expect(actions.setCollapse).toHaveBeenCalledWith('library', false)
    await act(() =>
      refreshLibraryViewStates({
        listen: async () => () => {},
        invoke: async <T,>() => ({ revision: 1, libraries: [], library_collapse: { library: false }, agent_presets: {}, selection: {} }) as T,
      }),
    )
    expect(rowIds()).toEqual([])
    expect(screen.getByRole('button', { name: 'Library 2 folders' }).getAttribute('aria-expanded')).toBe('false')
  })

  it('right-clicking the head offers Refresh of everything', async () => {
    await shown(viewOf(), [mount('team')], 'team')
    fireEvent.contextMenu(screen.getByRole('button', { name: 'Library 2 folders' }))
    expect(menuIds()).toEqual(['refresh'])
    fireEvent.click(menuItem('refresh')!)
    await waitFor(() => expect(busCalls('library.refresh')).toEqual([{ folder: null }]))
  })
})

describe('LibraryTreePane — mount actions (PRD R9 · OD3 · SD2)', () => {
  it('a healthy mount offers Change folder… · Remove | Rename… | Refresh; a ⚠ mount only the first two; the built-in only Hide built-in', async () => {
    await shown(viewOf(), [mount('team'), mount('gone', { state: 'missing' }), builtin], 'team')
    fireEvent.contextMenu(row('team'))
    expect(menuIds()).toEqual(['change-folder', 'remove', 'rename', 'refresh'])
    // Only what removes something is red (ui-rules R34).
    expect(menuIds().filter(id => menuItem(id!)!.hasAttribute('data-danger'))).toEqual(['remove'])
    fireEvent.mouseDown(document.body)
    fireEvent.contextMenu(row('gone'))
    expect(menuIds()).toEqual(['change-folder', 'remove'])
    fireEvent.mouseDown(document.body)
    fireEvent.contextMenu(row('built-in'))
    expect(menuIds()).toEqual(['hide-builtin'])
    fireEvent.click(menuItem('hide-builtin')!)
    expect(actions.setLayout).toHaveBeenCalledWith({ show_builtin: false })
  })

  // ADR-0515 decision 4: the built-in row offers "Restore deleted defaults" while library.status counts missing shipped files.
  it('the built-in offers Restore deleted defaults above Hide built-in while shipped files are missing', async () => {
    daemon.busCommand.mockImplementation(async name => {
      if (name === 'library.folders') return { folders: daemon.folders, unavailable: [] }
      if (name === 'library.restoreDeletedDefaults') return { restored: ['built-in/presets/default.yaml'], skipped: [] }
      return {}
    })
    await shown(viewOf(), [mount('team'), { ...builtin, deleted_defaults: 1 }], 'team')
    fireEvent.contextMenu(row('built-in'))
    expect(menuIds()).toEqual(['restore-deleted-defaults', 'hide-builtin'])
    fireEvent.click(menuItem('restore-deleted-defaults')!)
    await waitFor(() => expect(busCalls('library.restoreDeletedDefaults')).toEqual([{}]))
    expect(screen.queryByRole('alert')).toBeNull()
  })

  // Failure reporting rule a: the files it did not copy back are told to the person who clicked, also when it copied others.
  it('Restore deleted defaults tells which files it did not copy back and why, also after copying others', async () => {
    daemon.busCommand.mockImplementation(async name => {
      if (name === 'library.folders') return { folders: daemon.folders, unavailable: [] }
      if (name === 'library.restoreDeletedDefaults') {
        return {
          restored: ['built-in/settings/default.yaml'],
          skipped: [{ path: 'built-in/presets/default.yaml', code: 'name-exists', args: { path: 'built-in/presets/default.yaml', why: 'a folder' } }],
        }
      }
      return {}
    })
    await shown(viewOf(), [mount('team'), { ...builtin, deleted_defaults: 2 }], 'team')
    fireEvent.contextMenu(row('built-in'))
    fireEvent.click(menuItem('restore-deleted-defaults')!)
    const alert = await screen.findByRole('alert')
    expect(alert.textContent).toContain('Could not restore 1 deleted defaults (1 restored)')
    // In the visible text, not only a tooltip: a keyboard user reads which file and why.
    expect(alert.textContent).toContain('built-in/presets/default.yaml: name-exists — a folder')
    expect(alert.getAttribute('title')).toBeNull()
    // Many rows never take the tree's height: the alert sits in a bounded box with its own scroll, reachable by keyboard.
    const box = alert.closest<HTMLElement>('[data-library-tree-alert]')!
    expect(box.className.split(' ')).toEqual(expect.arrayContaining(['max-h-[40%]', 'overflow-y-auto', 'shrink-0']))
    expect(box.tabIndex).toBe(0)
  })

  it("a folder row's Refresh refreshes that folder", async () => {
    daemon.folders = [{ path: 'team/rules', name: 'rules', skill: false, hook: false }]
    await shown(viewOf({ expanded: ['team'] }), [mount('team')], 'team/rules')
    fireEvent.contextMenu(row('team/rules'))
    expect(menuIds()).toEqual(['refresh'])
    fireEvent.click(menuItem('refresh')!)
    await waitFor(() => expect(busCalls('library.refresh')).toEqual([{ folder: 'team/rules' }]))
  })

  it('Remove from library asks first for a healthy mount — Cancel removes nothing, Remove removes', async () => {
    // Only the clock a dialog's hold reads.
    vi.useFakeTimers({ toFake: ['performance'] })
    await shown(viewOf(), [mount('team')], 'team')
    fireEvent.contextMenu(row('team'))
    fireEvent.click(menuItem('remove')!)
    const dialog = await screen.findByRole('alertdialog')
    expect(within(dialog).getByText("Remove 'team' from the library?")).toBeTruthy()
    expect(within(dialog).getByText('No files will be deleted.')).toBeTruthy()
    expect(screen.getByTestId('library-mount-remove-hide')).toBeTruthy()
    // It removes something: the main button is red (ui-rules R28).
    expect(screen.getByTestId('library-mount-remove-confirm').dataset.danger).toBe('')
    fireEvent.click(screen.getByTestId('library-mount-remove-cancel'))
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull())
    expect(busCalls('library.removeMount')).toEqual([])
    // The next press comes a while later: its question does not follow the one cancelled.
    vi.advanceTimersByTime(MODAL_GUARD_MS)
    fireEvent.contextMenu(row('team'))
    fireEvent.click(menuItem('remove')!)
    fireEvent.click(await screen.findByTestId('library-mount-remove-confirm'))
    await waitFor(() => expect(busCalls('library.removeMount')).toEqual([{ mount: 'team' }]))
  })

  it.each([
    ['removed', []],
    ['renamed', [mount('crew')]],
  ])('a folder that goes from the tree with the focus on it leaves the arrows working: %s', async (_how, after) => {
    const view = viewOf()
    const others = [mount('mine'), mount('ours')]
    const out = await shown(view, [...others, mount('team')], 'team')
    act(() => screen.getByRole('tree').focus())
    fireEvent.keyDown(document.activeElement!, { key: 'End' })
    const focused = () => document.activeElement?.querySelector('[data-library-tree-row]')
    expect(focused()).toBe(row('team'))
    out.rerender(pane(view, [...others, ...after]))
    await waitFor(() => expect(row('team')).toBeNull())
    expect(focused()).toBe(row('mine'))
    fireEvent.keyDown(document.activeElement!, { key: 'ArrowDown' })
    expect(focused()).toBe(row('ours'))
  })

  it.each(['the dialog, then the list', 'the list, then the dialog'])('the first folder added from the empty tree takes [Add folder…] away and the tree has the focus: %s', async order => {
    let added: (answer: unknown) => void = () => {}
    shell.invoke.mockImplementation(async cmd => (cmd === 'os_pick_folder' ? 'D:/rules' : null))
    daemon.busCommand.mockImplementation(async name =>
      name === 'library.folders' ? { folders: [], unavailable: [] } : name === 'library.addMount' ? new Promise(resolve => (added = resolve)) : {},
    )
    const out = await shown(viewOf(), [builtin], 'built-in')
    const button = screen.getAllByRole('button', { name: 'Add folder…' })[1]
    expect(button.textContent).toBe('Add folder…')
    pressButton(button)
    fireEvent.change(await screen.findByTestId('library-mount-add-name'), { target: { value: 'team' } })
    fireEvent.click(screen.getByTestId('library-mount-add-confirm'))
    await waitFor(() => expect(busCalls('library.addMount')).toHaveLength(1))
    const listed = () => out.rerender(pane(viewOf(), [mount('team'), builtin]))
    const closed = async () => {
      await act(async () => added({}))
      expect(screen.queryByTestId('library-mount-add-overlay')).toBeNull()
    }
    if (order.startsWith('the list')) {
      listed()
      await closed()
    } else {
      await closed()
      expect(document.activeElement).toBe(button)
      listed()
    }
    expect(button.isConnected).toBe(false)
    expect(screen.getByRole('tree').contains(document.activeElement)).toBe(true)
  })

  it.each(['Save All', 'Discard All'])('the last draft gone by [%s], the tree has the focus and draws it', async how => {
    vi.useFakeTimers({ toFake: ['performance'] })
    // Forgets the daemon an earlier test watched with no shell.
    removeFakeDraftShell()
    const drafts = installFakeDraftShell()
    try {
      const empty = { presets: [], instructions: [], skills: [], hooks: [], settings: [], folders: [] }
      drafts.put('d', 'team/a.yaml', empty, { baseline: { ...empty, skills: [{ path: 'team/x', backend: null }] } })
      await shown(viewOf({ folder: 'team' }), [mount('team')], 'team')
      pressButton(await screen.findByTestId('drafts-unsaved'))
      pressButton(await screen.findByRole('button', { name: how }))
      if (how === 'Discard All') pressButton(await screen.findByTestId('drafts-discard-all-confirm'))
      await waitFor(() => expect(screen.queryByTestId('drafts-unsaved')).toBeNull())
      expect(document.activeElement?.contains(row('team'))).toBe(true)
      expect(screen.getByRole('tree').contains(document.activeElement)).toBe(true)
      expect(row('team').classList).toContain('row-selected')
    } finally {
      cleanup()
      removeFakeDraftShell()
    }
  })

  it('a folder that goes while the focus is elsewhere takes no focus', async () => {
    const view = viewOf()
    const out = await shown(view, [mount('team'), mount('mine')], 'team')
    out.rerender(pane(view, [mount('mine')]))
    await waitFor(() => expect(row('team')).toBeNull())
    expect(document.activeElement).toBe(document.body)
  })

  it('a ⚠ mount is removed at once', async () => {
    await shown(viewOf(), [mount('gone', { state: 'missing' })], 'gone')
    fireEvent.contextMenu(row('gone'))
    fireEvent.click(menuItem('remove')!)
    await waitFor(() => expect(busCalls('library.removeMount')).toEqual([{ mount: 'gone' }]))
    expect(screen.queryByRole('alertdialog')).toBeNull()
  })

  it('Add folder… picks a folder, asks its name, and a refusal stays in the prompt', async () => {
    shell.invoke.mockImplementation(async cmd => (cmd === 'os_pick_folder' ? 'D:/rules' : null))
    daemon.busCommand.mockImplementation(async (name, args) => {
      if (name === 'library.folders') return { folders: [], unavailable: [] }
      if (name === 'library.addMount' && (args as { name: string }).name === 'team') {
        throw new BusCommandError({ code: 'CONFLICT', message: 'taken', args: { code: 'mount-name-taken', args: { name: 'team' } } })
      }
      return {}
    })
    await shown(viewOf(), [mount('team')], 'team')
    fireEvent.click(screen.getByRole('button', { name: 'Add folder…' }))
    const name = await screen.findByTestId('library-mount-add-name')
    expect(shell.invoke).toHaveBeenCalledWith('os_pick_folder', { title: 'Choose a folder to add to the library' })
    expect(screen.getByTestId('library-mount-add-folder').textContent).toBe('D:/rules')
    expect(screen.getByTestId('library-mount-add-confirm').getAttribute('aria-disabled')).toBe('true')
    fireEvent.change(name, { target: { value: ' team ' } })
    // ADR-0518: a press on the backdrop does nothing — the typed name stays.
    fireEvent.mouseDown(screen.getByTestId('library-mount-add-overlay'), { button: 0 })
    expect((screen.getByTestId('library-mount-add-name') as HTMLInputElement).value).toBe(' team ')
    fireEvent.click(screen.getByTestId('library-mount-add-confirm'))
    expect((await screen.findByTestId('library-mount-add-name-error')).textContent).toBe('The name team is already used.')
    fireEvent.change(name, { target: { value: 'rules' } })
    fireEvent.click(screen.getByTestId('library-mount-add-confirm'))
    await waitFor(() => expect(screen.queryByTestId('library-mount-add-overlay')).toBeNull())
    expect(busCalls('library.addMount')).toEqual([
      { name: 'team', path: 'D:/rules' },
      { name: 'rules', path: 'D:/rules' },
    ])
  })

  it('a cancelled picker opens no prompt', async () => {
    await shown(viewOf(), [mount('team')], 'team')
    fireEvent.click(screen.getByRole('button', { name: 'Add folder…' }))
    await waitFor(() => expect(shell.invoke).toHaveBeenCalledWith('os_pick_folder', expect.anything()))
    expect(screen.queryByTestId('library-mount-add-overlay')).toBeNull()
  })

  it('Change folder… points the mount at the picked folder', async () => {
    shell.invoke.mockImplementation(async cmd => (cmd === 'os_pick_folder' ? 'E:/moved' : null))
    await shown(viewOf(), [mount('gone', { state: 'missing' })], 'gone')
    fireEvent.contextMenu(row('gone'))
    fireEvent.click(menuItem('change-folder')!)
    await waitFor(() => expect(busCalls('library.relocateMount')).toEqual([{ mount: 'gone', path: 'E:/moved' }]))
  })

  it('Rename… shows the plan the daemon asks to confirm, and confirming sends its tokens', async () => {
    const plan = {
      mount: 'team',
      to: 'crew',
      files: [{ mount: 'team', git: true, paths: ['team/p.yaml'] }],
      unread: [],
      agents: [{ id: '1', name: 'alice' }],
      whole_files: true,
      already_pointing: { presets: 0, agents: 0 },
    }
    daemon.busCommand.mockImplementation(async (name, args) => {
      if (name === 'library.folders') return { folders: [], unavailable: [] }
      if (name === 'library.renameMount' && !(args as { yes?: boolean }).yes) {
        throw new BusCommandError({
          code: 'CONFLICT',
          message: 'unconfirmed',
          args: { code: 'mount-rename-unconfirmed', args: { plan, root_generation: 4, plan_digest: 'dg' } },
        })
      }
      return { stopped: null }
    })
    await shown(viewOf(), [mount('team')], 'team')
    fireEvent.contextMenu(row('team'))
    fireEvent.click(menuItem('rename')!)
    const name = await screen.findByTestId('library-mount-rename-name-name')
    expect((name as HTMLInputElement).value).toBe('team')
    fireEvent.change(name, { target: { value: 'crew' } })
    // The plan follows the name prompt just answered: its [Rename] is held, so the clock is the test's from here.
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'performance'] })
    const advance = (ms: number) => act(async () => void (await vi.advanceTimersByTimeAsync(ms)))
    fireEvent.click(screen.getByTestId('library-mount-rename-name-confirm'))
    await advance(0)
    const planBody = screen.getByTestId('library-mount-rename-plan')
    expect(planBody.textContent).toContain('team/p.yaml')
    expect(planBody.textContent).toContain('(in a git working tree)')
    expect(planBody.textContent).toContain('Agents re-pointed: alice')
    expect(screen.getByText("Rename 'team' to 'crew'?")).toBeTruthy()
    // ADR-0518 decision 2: one dialog at a time.
    expect(screen.queryByTestId('library-mount-rename-name-overlay')).toBeNull()
    fireEvent.click(screen.getByTestId('library-mount-rename-confirm'))
    await advance(0)
    expect(busCalls('library.renameMount')).toEqual([{ mount: 'team', to: 'crew' }])
    await advance(MODAL_GUARD_MS)
    fireEvent.click(screen.getByTestId('library-mount-rename-confirm'))
    await advance(0)
    expect(screen.queryByTestId('library-mount-rename-name-overlay')).toBeNull()
    expect(busCalls('library.renameMount')).toEqual([
      { mount: 'team', to: 'crew' },
      { mount: 'team', to: 'crew', yes: true, root_generation: 4, plan_digest: 'dg' },
    ])
  })

  it('a plan cancelled or refused brings the name prompt back with the typed name', async () => {
    const plan = { mount: 'team', to: 'crew', files: [], unread: [], agents: [], whole_files: true, already_pointing: { presets: 0, agents: 0 } }
    daemon.busCommand.mockImplementation(async (name, args) => {
      if (name === 'library.folders') return { folders: [], unavailable: [] }
      if (name !== 'library.renameMount') return {}
      if ((args as { yes?: boolean }).yes) throw new BusCommandError({ code: 'INTERNAL', message: 'disk full' })
      throw new BusCommandError({
        code: 'CONFLICT',
        message: 'unconfirmed',
        args: { code: 'mount-rename-unconfirmed', args: { plan, root_generation: 4, plan_digest: 'dg' } },
      })
    })
    await shown(viewOf(), [mount('team')], 'team')
    fireEvent.contextMenu(row('team'))
    fireEvent.click(menuItem('rename')!)
    fireEvent.change(await screen.findByTestId('library-mount-rename-name-name'), { target: { value: 'crew' } })
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'performance'] })
    const advance = (ms: number) => act(async () => void (await vi.advanceTimersByTimeAsync(ms)))
    const press = async (id: string) => {
      fireEvent.click(screen.getByTestId(id))
      await advance(0)
    }
    await press('library-mount-rename-name-confirm')
    expect(screen.queryByTestId('library-mount-rename-name-overlay')).toBeNull()
    // Each dialog comes right after another one, so its first second is held (ADR-0547).
    await advance(MODAL_GUARD_MS)
    await press('library-mount-rename-cancel')
    expect((screen.getByTestId('library-mount-rename-name-name') as HTMLInputElement).value).toBe('crew')
    expect(document.activeElement).toBe(screen.getByTestId('library-mount-rename-name-name'))
    expect(screen.queryByTestId('library-mount-rename-name-name-error')).toBeNull()
    await advance(MODAL_GUARD_MS)
    await press('library-mount-rename-name-confirm')
    expect(busCalls('library.renameMount')).toHaveLength(2)
    await advance(MODAL_GUARD_MS)
    await press('library-mount-rename-confirm')
    expect(busCalls('library.renameMount')).toHaveLength(3)
    expect(screen.getByTestId('library-mount-rename-name-name-error').textContent).toContain('disk full')
    expect((screen.getByTestId('library-mount-rename-name-name') as HTMLInputElement).value).toBe('crew')
  })

  it('renaming the mount being shown moves the view and its open folders to the new name', async () => {
    daemon.busCommand.mockImplementation(async name => {
      if (name === 'library.folders') return { folders: [], unavailable: [] }
      if (name === 'library.renameMount') return { stopped: null }
      return {}
    })
    await shown(viewOf({ folder: 'team/rules', expanded: ['team', 'team/rules', 'mine'] }), [mount('team'), mount('mine')], 'team')
    fireEvent.contextMenu(row('team'))
    fireEvent.click(menuItem('rename')!)
    fireEvent.change(await screen.findByTestId('library-mount-rename-name-name'), { target: { value: 'crew' } })
    fireEvent.click(screen.getByTestId('library-mount-rename-name-confirm'))
    await waitFor(() => expect(actions.navigate).toHaveBeenCalledWith('crew/rules'))
    expect(actions.setLayout).toHaveBeenCalledWith({ expanded: ['crew', 'crew/rules', 'mine'] })
  })

  it('renaming another mount leaves the view where it is', async () => {
    daemon.busCommand.mockImplementation(async name => {
      if (name === 'library.folders') return { folders: [], unavailable: [] }
      if (name === 'library.renameMount') return { stopped: null }
      return {}
    })
    await shown(viewOf({ folder: 'mine', expanded: ['mine'] }), [mount('team'), mount('mine')], 'team')
    fireEvent.contextMenu(row('team'))
    fireEvent.click(menuItem('rename')!)
    fireEvent.change(await screen.findByTestId('library-mount-rename-name-name'), { target: { value: 'crew' } })
    fireEvent.click(screen.getByTestId('library-mount-rename-name-confirm'))
    await waitFor(() => expect(screen.queryByTestId('library-mount-rename-name-overlay')).toBeNull())
    expect(actions.navigate).not.toHaveBeenCalled()
    expect(actions.setLayout).not.toHaveBeenCalled()
  })

  it('removing the mount being shown goes to the library top; removing another does not move the view', async () => {
    await shown(viewOf({ folder: 'gone/rules' }), [mount('gone', { state: 'missing' }), mount('far', { state: 'missing' })], 'gone')
    fireEvent.contextMenu(row('far'))
    fireEvent.click(menuItem('remove')!)
    await waitFor(() => expect(busCalls('library.removeMount')).toEqual([{ mount: 'far' }]))
    expect(actions.navigate).not.toHaveBeenCalled()
    fireEvent.contextMenu(row('gone'))
    fireEvent.click(menuItem('remove')!)
    await waitFor(() => expect(actions.navigate).toHaveBeenCalledWith(null))
  })

  it("the tree's Refresh marks the library reads stale, so the folders are read again", async () => {
    await shown(viewOf(), [mount('team')], 'team')
    await waitFor(() => expect(busCalls('library.folders')).toHaveLength(1))
    fireEvent.click(screen.getByRole('button', { name: 'Refresh' }))
    await waitFor(() => expect(busCalls('library.folders')).toHaveLength(2))
  })
})

describe('LibraryTreePane — the ⋮ button of a row (ui-rules R34)', () => {
  const menuBox = () => document.querySelector<HTMLElement>('[role="menu"]')
  const more = (name: string) => screen.getByRole('button', { name: `More actions for “${name}”` })

  it('opens what a right-click on the row opens, for a mount, the built-in and a folder', async () => {
    daemon.folders = [{ path: 'team/review', name: 'review', skill: true, hook: false }]
    await shown(viewOf({ expanded: ['team'] }), [mount('team'), builtin], 'team/review')
    for (const id of ['team', 'team/review', 'built-in']) {
      fireEvent.contextMenu(row(id))
      const rightClick = menuIds()
      expect(rightClick.length).toBeGreaterThan(0)
      fireEvent.mouseDown(document.body)
      expect(menuBox()).toBeNull()
      fireEvent.click(more(id.split('/').pop()!))
      expect(menuIds()).toEqual(rightClick)
      fireEvent.mouseDown(document.body)
    }
  })

  it('a press shows no folder; the tree keeps the keyboard focus, on that row', async () => {
    daemon.folders = [{ path: 'team/review', name: 'review', skill: true, hook: false }]
    await shown(viewOf({ expanded: ['team'] }), [mount('team')], 'team/review')
    const tree = document.querySelector<HTMLElement>('[role="tree"]')!
    expect(more('review').tabIndex).toBe(-1)
    more('review').focus()
    fireEvent.click(more('review'))
    await waitFor(() => expect(document.activeElement).toBe(menuBox()))
    fireEvent.keyDown(menuBox()!, { key: 'Escape' })
    expect(document.activeElement).toBe(row('team/review').closest('[role="treeitem"]'))
    expect(tree.contains(document.activeElement)).toBe(true)
    expect(actions.navigate).not.toHaveBeenCalled()
    // The focused row is the one Enter shows.
    fireEvent.keyDown(document.activeElement!, { key: 'Enter' })
    expect(actions.navigate).toHaveBeenCalledWith('team/review')
  })
})

describe('LibraryTreePane — keys pressed in the open menu of a ⋮ button', () => {
  const menuBox = () => document.querySelector<HTMLElement>('[role="menu"]')

  it('do nothing in the tree behind it: no folder opens or closes, no letter moves the focus, no second menu opens', async () => {
    daemon.folders = [
      { path: 'team/review', name: 'review', skill: true, hook: false },
      { path: 'mine/rules', name: 'rules', skill: false, hook: false },
    ]
    await shown(viewOf({ expanded: ['team'] }), [mount('team'), mount('mine')], 'team/review')
    for (const [name, key] of [['team', 'ArrowLeft'], ['mine', 'ArrowRight']]) {
      fireEvent.click(screen.getByRole('button', { name: `More actions for “${name}”` }))
      await waitFor(() => expect(document.activeElement).toBe(menuBox()))
      for (const pressed of [key, 'r', '*', 'PageDown', 'ContextMenu']) {
        fireEvent.keyDown(document.activeElement!, { key: pressed })
        expect(menuIds()).toEqual(['change-folder', 'remove', 'rename', 'refresh'])
      }
      expect(rowIds()).toEqual(['team', 'team/review', 'mine'])
      fireEvent.keyDown(menuBox()!, { key: 'Escape' })
      // Still the row of the button: Enter shows it.
      actions.navigate.mockClear()
      fireEvent.keyDown(document.activeElement!, { key: 'Enter' })
      expect(actions.navigate.mock.calls).toEqual([[name]])
    }
    expect(actions.setLayout).not.toHaveBeenCalled()
  })
})

describe('LibraryTreePane — the row menu by keyboard (PRD R50)', () => {
  const menuBox = () => document.querySelector<HTMLElement>('[role="menu"]')

  it("the Menu key or Shift+F10 opens the focused row's menu under the row; Esc closes it and the focus goes back to the tree", async () => {
    daemon.folders = [{ path: 'team/review', name: 'review', skill: true, hook: false }]
    await shown(viewOf({ expanded: ['team'] }), [mount('team')], 'team/review')
    fireEvent.click(row('team/review'))
    const tree = document.activeElement as HTMLElement
    expect(tree.contains(row('team/review'))).toBe(true)
    vi.spyOn(row('team/review'), 'getBoundingClientRect').mockReturnValue(new DOMRect(14, 24, 200, 24))
    fireEvent.keyDown(tree, { key: 'F10' })
    expect(menuBox()).toBeNull()
    fireEvent.keyDown(tree, { key: 'F10', shiftKey: true })
    expect(menuIds()).toEqual(['show-in-graph', 'refresh'])
    // Under the row (bottom 48), at its left edge.
    expect(menuBox()!.style.left).toBe('14px')
    expect(parseFloat(menuBox()!.style.top)).toBeGreaterThanOrEqual(48)
    await waitFor(() => expect(document.activeElement).toBe(menuBox()))
    fireEvent.keyDown(menuBox()!, { key: 'Escape' })
    expect(menuBox()).toBeNull()
    expect(document.activeElement).toBe(tree)
    fireEvent.keyDown(tree, { key: 'ContextMenu' })
    expect(menuIds()).toEqual(['show-in-graph', 'refresh'])
  })

  it('a row with no room below gets its keyboard menu above it, clear of the row', async () => {
    daemon.folders = [{ path: 'team/review', name: 'review', skill: true, hook: false }]
    await shown(viewOf({ expanded: ['team'] }), [mount('team')], 'team/review')
    fireEvent.click(row('team/review'))
    const tree = document.activeElement as HTMLElement
    const bottom = window.innerHeight
    const rects = vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
      if (this.getAttribute('role') === 'menu') return new DOMRect(0, 0, 150, 100)
      return this.dataset.libraryTreeRow === 'team/review' ? new DOMRect(14, bottom - 30, 200, 24) : new DOMRect(0, 0, 300, bottom)
    })
    fireEvent.keyDown(tree, { key: 'F10', shiftKey: true })
    expect(parseFloat(menuBox()!.style.top) + 100).toBeLessThanOrEqual(bottom - 30)
    rects.mockRestore()
  })
})

describe('LibraryTreePane — "Show in reference graph" (OD6 · Q10 · Q11)', () => {
  const separatorBefore = (id: string) => menuItem(id)!.parentElement!.querySelector(':scope > [role="separator"]') !== null

  beforeEach(() => {
    graph.show.mockReset()
    graph.show.mockImplementation(async () => {})
  })

  it('a skill or hook folder has it in its own group before Refresh; a plain folder and a mount have none', async () => {
    daemon.folders = [
      { path: 'team/rules', name: 'rules', skill: false, hook: false },
      { path: 'team/review', name: 'review', skill: true, hook: false },
      { path: 'team/guard', name: 'guard', skill: false, hook: true },
    ]
    await shown(viewOf({ expanded: ['team'] }), [mount('team')], 'team/review')
    fireEvent.contextMenu(row('team/review'))
    expect(menuIds()).toEqual(['show-in-graph', 'refresh'])
    expect(menuItem('show-in-graph')!.textContent).toBe('Show in reference graph')
    expect(separatorBefore('refresh')).toBe(true)
    fireEvent.click(menuItem('show-in-graph')!)
    expect(graph.show).toHaveBeenCalledWith({ item: 'team/review' })
    fireEvent.contextMenu(row('team/guard'))
    expect(menuIds()).toEqual(['show-in-graph', 'refresh'])
    fireEvent.mouseDown(document.body)
    fireEvent.contextMenu(row('team/rules'))
    expect(menuIds()).toEqual(['refresh'])
    fireEvent.mouseDown(document.body)
    fireEvent.contextMenu(row('team'))
    expect(menuIds()).not.toContain('show-in-graph')
  })

  it('a failure shows in the line under the head', async () => {
    daemon.folders = [{ path: 'team/review', name: 'review', skill: true, hook: false }]
    graph.show.mockRejectedValue(new Error('no UI is open'))
    await shown(viewOf({ expanded: ['team'] }), [mount('team')], 'team/review')
    fireEvent.contextMenu(row('team/review'))
    fireEvent.click(menuItem('show-in-graph')!)
    await waitFor(() => expect(screen.getByRole('alert').textContent).toContain('review could not be shown in the reference graph: no UI is open'))
    graph.show.mockRejectedValue(new CommandFailure('NOT_FOUND', 'item not in graph'))
    fireEvent.contextMenu(row('team/review'))
    fireEvent.click(menuItem('show-in-graph')!)
    await waitFor(() => expect(screen.getByRole('alert').textContent).toContain('Not in the reference graph'))
  })
})

import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const screenCommand = vi.hoisted(() => ({ run: vi.fn(async (_name: string, _args: unknown): Promise<unknown> => ({})) }))
vi.mock('../../../api/libraryScreenCommand', () => ({
  runLibraryScreenCommand: (name: string, args: unknown) => screenCommand.run(name, args),
}))

import { installFakeDraftShell, removeFakeDraftShell, type FakeDraftShell } from '../../../api/testing/fakeDraftShell'
import { entryArgs, type DraftLists } from '../../../components/preset/presetDraft'
import UnsavedDrafts from './UnsavedDrafts'

const lists = (skills: string[]): DraftLists => ({
  presets: [],
  instructions: [],
  skills: skills.map(path => ({ path, backend: null })),
  hooks: [],
  settings: [],
  folders: [],
})

let shell: FakeDraftShell

/** A dirty draft of `path`, as another view left it. */
function dirty(path: string) {
  shell.put('d', path, entryArgs(lists([])), { baseline: entryArgs(lists(['team/a'])) })
}

const button = () => screen.getByTestId('drafts-unsaved')
const popover = () => screen.getByRole('dialog', { name: 'Unsaved presets' })

beforeEach(() => {
  shell = installFakeDraftShell()
  screenCommand.run.mockReset()
  screenCommand.run.mockImplementation(async name => (name === 'libraryView.reveal' ? { number: 3 } : {}))
})

afterEach(() => {
  cleanup()
  removeFakeDraftShell()
})

describe('"N unsaved ▾" (ui-rules R7)', () => {
  it('shows nothing while no draft is unsaved; counts them from draft_list and follows drafts:changed', async () => {
    render(<UnsavedDrafts daemonId="d" />)
    await waitFor(() => expect(shell.callsOf('draft_list')).toHaveLength(1))
    expect(screen.queryByTestId('drafts-unsaved')).toBeNull()
    shell.emit('drafts:changed', { daemon_id: 'd', path: 'team/p.yaml', dirty: true, saving: false })
    await waitFor(() => expect(button().textContent).toBe('1 unsaved'))
    shell.emit('drafts:changed', { daemon_id: 'other', path: 'team/x.yaml', dirty: true, saving: false })
    shell.emit('drafts:changed', { daemon_id: 'd', path: 'team/p.yaml', dirty: false, saving: false })
    await waitFor(() => expect(screen.queryByTestId('drafts-unsaved')).toBeNull())
  })

  it('lists the dirty presets by path; a press shows that preset in a library slot as a preset', async () => {
    dirty('team/b.yaml')
    dirty('team/a.yaml')
    render(<UnsavedDrafts daemonId="d" />)
    await waitFor(() => expect(button().textContent).toBe('2 unsaved'))
    fireEvent.click(button())
    const rows = within(popover()).getAllByRole('listitem').map(li => li.textContent)
    expect(rows).toEqual(['team/a.yaml', 'team/b.yaml'])
    fireEvent.click(within(popover()).getByRole('button', { name: 'team/a.yaml' }))
    await waitFor(() =>
      expect(screenCommand.run.mock.calls).toEqual([
        ['slot.focusLast', { kind: 'Library', prefer_unlocked: true }],
        ['libraryView.reveal', { path: 'team/a.yaml' }],
        ['libraryView.select', { number: 3, paths: ['team/a.yaml'], kinds: ['preset'] }],
      ]),
    )
  })

  // ADR-0524: the shell picks an unlocked library slot first; with every one locked it picks one, which is unlocked to follow the row.
  it('a press opens the row in the library slot find-and-focus picks, unlocked first, and unlocks it', async () => {
    screenCommand.run.mockImplementation(async name =>
      name === 'slot.focusLast'
        ? { found: true, slot_id: 's2', layout: [{ slot_id: 's1', library: 1 }, { slot_id: 's2', library: 2 }] }
        : {},
    )
    dirty('team/a.yaml')
    render(<UnsavedDrafts daemonId="d" />)
    await waitFor(() => expect(button().textContent).toBe('1 unsaved'))
    fireEvent.click(button())
    fireEvent.click(within(popover()).getByRole('button', { name: 'team/a.yaml' }))
    await waitFor(() =>
      expect(screenCommand.run.mock.calls).toEqual([
        ['slot.focusLast', { kind: 'Library', prefer_unlocked: true }],
        ['libraryView.setLock', { number: 2, locked: false }],
        ['libraryView.reveal', { number: 2, path: 'team/a.yaml' }],
        ['libraryView.select', { number: 2, paths: ['team/a.yaml'], kinds: ['preset'] }],
      ]),
    )
  })

  it('[Save All] saves without asking; a failed row keeps its draft and says why in the popover', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    dirty('team/a.yaml')
    dirty('team/b.yaml')
    shell.save = async path => {
      if (path === 'team/b.yaml') throw new Error('link lost')
      return 'r2'
    }
    render(<UnsavedDrafts daemonId="d" />)
    await waitFor(() => expect(button().textContent).toBe('2 unsaved'))
    fireEvent.click(button())
    fireEvent.click(within(popover()).getByRole('button', { name: 'Save All' }))
    await waitFor(() => expect(button().textContent).toBe('1 unsaved'))
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(shell.callsOf('draft_save_all')).toEqual([{ daemonId: 'd' }])
    expect(within(popover()).getByRole('alert').textContent).toBe('the save may not have completed — save again to be sure')
  })

  it('[Discard All] asks first, with no "Do not ask me again"; Cancel discards nothing, confirming reverts every one', async () => {
    dirty('team/a.yaml')
    render(<UnsavedDrafts daemonId="d" />)
    await waitFor(() => expect(button().textContent).toBe('1 unsaved'))
    fireEvent.click(button())
    fireEvent.click(within(popover()).getByRole('button', { name: 'Discard All' }))
    await waitFor(() => expect(screen.getByRole('alertdialog').textContent).toContain('Discard the unsaved changes of 1 preset?'))
    expect(screen.queryByTestId('drafts-discard-all-hide')).toBeNull()
    fireEvent.click(screen.getByTestId('drafts-discard-all-cancel'))
    expect(shell.callsOf('draft_discard_all')).toEqual([])
    fireEvent.click(within(popover()).getByRole('button', { name: 'Discard All' }))
    fireEvent.click(await screen.findByTestId('drafts-discard-all-confirm'))
    await waitFor(() => expect(shell.callsOf('draft_discard_all')).toEqual([{ daemonId: 'd' }]))
    await waitFor(() => expect(screen.queryByTestId('drafts-unsaved')).toBeNull())
  })

  it('carries ⚠ "Drafts could not be written to disk" while a draft is unwritten', async () => {
    dirty('team/a.yaml')
    render(<UnsavedDrafts daemonId="d" />)
    await waitFor(() => expect(button()).toBeTruthy())
    shell.emit('drafts:unwritten', { failed: true })
    await waitFor(() => expect(button().title).toBe('Drafts could not be written to disk'))
    expect(within(button()).getByLabelText('Drafts could not be written to disk')).toBeTruthy()
    shell.emit('drafts:unwritten', { failed: false })
    await waitFor(() => expect(button().title).toBe('Unsaved presets'))
  })
})

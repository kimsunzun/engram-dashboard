import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const screenCommand = vi.hoisted(() => ({ run: vi.fn(async (_name: string, _args: unknown): Promise<unknown> => ({})) }))
vi.mock('../../../api/libraryScreenCommand', () => ({
  runLibraryScreenCommand: (name: string, args: unknown) => screenCommand.run(name, args),
}))

import { installFakeDraftShell, removeFakeDraftShell, type FakeDraftShell } from '../../../api/testing/fakeDraftShell'
import { fakeKeybindingsClient } from '../../../api/testing/fakeKeybindingsClient'
import { installKeybindings } from '../../../commands/keybindings'
import { entryArgs, type DraftLists } from '../../../components/preset/presetDraft'
import { MODAL_GUARD_MS } from '../../../components/ui/Modal'
import { TabShownContext } from '../../../components/ui/tabShown'
// ADR-0530: registers `popup.close` and its `popup` / `global` Esc rows.
import '../../../keymap/coreBindings'
import { topmostOpenPopup } from '../../../keymap/openPopups'
import UnsavedDrafts from './UnsavedDrafts'
import { answerBack } from '../../../device/backLayers'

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
  vi.useRealTimers()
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
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Unsaved presets' })).toBeNull())
    // ADR-0524: one shell step — it picks an unlocked editor first and unlocks the picked one only with every other locked.
    expect(screenCommand.run.mock.calls).toEqual([['libraryView.reveal', { path: 'team/a.yaml', preset: true }]])
  })

  it('[Save All] is the main button, [Discard All] an ordinary one in red (ui-rules R34)', async () => {
    dirty('team/a.yaml')
    render(<UnsavedDrafts daemonId="d" />)
    await waitFor(() => expect(button().textContent).toBe('1 unsaved'))
    fireEvent.click(button())
    const look = (name: string) => {
      const { kind, danger } = within(popover()).getByRole('button', { name }).dataset
      return { kind, danger: danger !== undefined }
    }
    expect(look('Save All')).toEqual({ kind: 'main', danger: false })
    expect(look('Discard All')).toEqual({ kind: 'ordinary', danger: true })
  })

  it('Back closes the list and puts the focus back on its button', async () => {
    dirty('team/a.yaml')
    render(<UnsavedDrafts daemonId="d" />)
    await waitFor(() => expect(button().textContent).toBe('1 unsaved'))
    fireEvent.click(button())
    expect(popover()).toBeTruthy()
    act(() => void answerBack())
    expect(document.querySelector('[role="dialog"]')).toBeNull()
    expect(document.activeElement).toBe(button())
  })

  it('the list closes when its tab stops being shown', async () => {
    dirty('team/a.yaml')
    const inTab = (tabShown: boolean) => (
      <TabShownContext value={tabShown}>
        <UnsavedDrafts daemonId="d" />
      </TabShownContext>
    )
    const view = render(inTab(true))
    await waitFor(() => expect(button().textContent).toBe('1 unsaved'))
    fireEvent.click(button())
    expect(popover()).toBeTruthy()
    view.rerender(inTab(false))
    expect(document.querySelector('[role="dialog"]')).toBeNull()
  })

  // ADR-0524: the unlock is the shell's, inside the reveal — a refused reveal (512 open folders) sends no unlock of its own and
  //   says why on the popover's line.
  it('a refused reveal sends nothing else and says why; the popover stays', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    screenCommand.run.mockImplementation(async () => {
      throw new Error('revealing would hold more than 512 open tree folders')
    })
    dirty('team/a.yaml')
    render(<UnsavedDrafts daemonId="d" />)
    await waitFor(() => expect(button().textContent).toBe('1 unsaved'))
    fireEvent.click(button())
    fireEvent.click(within(popover()).getByRole('button', { name: 'team/a.yaml' }))
    await waitFor(() => expect(within(popover()).getByRole('alert').textContent).toContain('512 open tree folders'))
    expect(screenCommand.run.mock.calls).toEqual([['libraryView.reveal', { path: 'team/a.yaml', preset: true }]])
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
    // Only the clock a dialog's hold reads.
    vi.useFakeTimers({ toFake: ['performance'] })
    dirty('team/a.yaml')
    render(<UnsavedDrafts daemonId="d" />)
    await waitFor(() => expect(button().textContent).toBe('1 unsaved'))
    fireEvent.click(button())
    fireEvent.click(within(popover()).getByRole('button', { name: 'Discard All' }))
    await waitFor(() => expect(screen.getByRole('alertdialog').textContent).toContain('Discard the unsaved changes of 1 preset?'))
    expect(screen.queryByTestId('drafts-discard-all-hide')).toBeNull()
    fireEvent.click(screen.getByTestId('drafts-discard-all-cancel'))
    expect(shell.callsOf('draft_discard_all')).toEqual([])
    // The next press comes a while later: its question does not follow the one cancelled.
    vi.advanceTimersByTime(MODAL_GUARD_MS)
    fireEvent.click(within(popover()).getByRole('button', { name: 'Discard All' }))
    fireEvent.click(await screen.findByTestId('drafts-discard-all-confirm'))
    await waitFor(() => expect(shell.callsOf('draft_discard_all')).toEqual([{ daemonId: 'd' }]))
    await waitFor(() => expect(screen.queryByTestId('drafts-unsaved')).toBeNull())
  })

  it('a press while the [Discard All] question is open leaves the list open; once it is answered a press outside closes it again', async () => {
    dirty('team/a.yaml')
    render(<UnsavedDrafts daemonId="d" />)
    await waitFor(() => expect(button().textContent).toBe('1 unsaved'))
    fireEvent.click(button())
    fireEvent.click(within(popover()).getByRole('button', { name: 'Discard All' }))
    fireEvent.mouseDown(await screen.findByTestId('drafts-discard-all-overlay'))
    fireEvent.mouseDown(screen.getByTestId('drafts-discard-all-cancel'))
    fireEvent.click(screen.getByTestId('drafts-discard-all-cancel'))
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull())
    expect(popover()).toBeTruthy()
    fireEvent.mouseDown(document.body)
    expect(screen.queryByRole('dialog', { name: 'Unsaved presets' })).toBeNull()
  })

  describe('as an open popup (ADR-0530 decision 1)', () => {
    let dispose: (() => void) | null = null
    beforeEach(() => {
      dispose = installKeybindings(fakeKeybindingsClient().client)
    })
    afterEach(() => {
      dispose?.()
      dispose = null
    })
    const list = () => screen.queryByRole('dialog', { name: 'Unsaved presets' })
    const esc = () => fireEvent.keyDown(document.activeElement!, { key: 'Escape' })

    /** The list opened from its button, beside another control. */
    async function openList() {
      dirty('team/a.yaml')
      render(
        <>
          <UnsavedDrafts daemonId="d" />
          <button data-testid="elsewhere" />
        </>,
      )
      await waitFor(() => expect(button().textContent).toBe('1 unsaved'))
      act(() => button().focus())
      fireEvent.click(button())
      expect(popover().contains(document.activeElement)).toBe(true)
    }
    const dropFocus = () => {
      act(() => (document.activeElement as HTMLElement).blur())
      expect(document.activeElement).toBe(document.body)
    }

    it('closes when the focus goes elsewhere, and leaves it there; on its own button it stays open', async () => {
      await openList()
      act(() => button().focus())
      expect(list()).not.toBeNull()
      act(() => screen.getByTestId('elsewhere').focus())
      expect(list()).toBeNull()
      expect(document.activeElement).toBe(screen.getByTestId('elsewhere'))
      expect(topmostOpenPopup()).toBeUndefined()
    })

    it('Esc closes it with the focus on the body, and the focus goes back to its button', async () => {
      await openList()
      dropFocus()
      esc()
      expect(list()).toBeNull()
      expect(document.activeElement).toBe(button())
    })

    it('Esc unbound leaves it open', async () => {
      dispose?.()
      dispose = installKeybindings(
        fakeKeybindingsClient({ rev: 1, file: 'ok', bindings: [{ key: 'escape', command: null, area: 'popup' }] }).client,
      )
      await openList()
      esc()
      expect(list()).not.toBeNull()
    })

    it('stays open while its [Discard All] question has the focus; Esc answers the question first, then closes the list', async () => {
      await openList()
      fireEvent.click(within(popover()).getByRole('button', { name: 'Discard All' }))
      const question = await screen.findByRole('alertdialog')
      expect(question.contains(document.activeElement)).toBe(true)
      expect(list()).not.toBeNull()
      esc()
      await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull())
      expect(list()).not.toBeNull()
      expect(shell.callsOf('draft_discard_all')).toEqual([])
      dropFocus()
      esc()
      expect(list()).toBeNull()
    })

    it('a list that went with its last draft does not come back by itself with the next one', async () => {
      await openList()
      shell.emit('drafts:changed', { daemon_id: 'd', path: 'team/a.yaml', dirty: false, saving: false })
      await waitFor(() => expect(screen.queryByTestId('drafts-unsaved')).toBeNull())
      expect(topmostOpenPopup()).toBeUndefined()
      shell.emit('drafts:changed', { daemon_id: 'd', path: 'team/b.yaml', dirty: true, saving: false })
      await waitFor(() => expect(button().textContent).toBe('1 unsaved'))
      expect(list()).toBeNull()
      expect(topmostOpenPopup()).toBeUndefined()
    })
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

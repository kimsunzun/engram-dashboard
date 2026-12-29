import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const screenCommand = vi.hoisted(() => ({ run: vi.fn(async (_name: string, _args: unknown): Promise<unknown> => ({})) }))
vi.mock('../../../api/libraryScreenCommand', () => ({
  runLibraryScreenCommand: (name: string, args: unknown) => screenCommand.run(name, args),
}))

import { fakeKeybindingsClient } from '../../../api/testing/fakeKeybindingsClient'
import { installFakeDraftShell, removeFakeDraftShell, type FakeDraftShell } from '../../../api/testing/fakeDraftShell'
import { installKeybindings } from '../../../commands/keybindings'
import '../../../keymap/coreBindings'
import { entryArgs, type DraftLists } from '../../../components/preset/presetDraft'
import { MODAL_GUARD_MS } from '../../../components/ui/Modal'
import { TabShownContext } from '../../../components/ui/tabShown'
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

  it('[Save All] is the main button, [Discard All] an ordinary one without red: it opens the question (ui-rules R34)', async () => {
    dirty('team/a.yaml')
    render(<UnsavedDrafts daemonId="d" />)
    await waitFor(() => expect(button().textContent).toBe('1 unsaved'))
    fireEvent.click(button())
    const look = (name: string) => {
      const { kind, danger } = within(popover()).getByRole('button', { name }).dataset
      return { kind, danger: danger !== undefined }
    }
    expect(look('Save All')).toEqual({ kind: 'main', danger: false })
    expect(look('Discard All')).toEqual({ kind: 'ordinary', danger: false })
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

  it.each(['with the focus in it', 'after a press on its padding'])('after the [Discard All] question is cancelled the list has the focus again, and Esc closes it (%s)', async how => {
    dirty('team/a.yaml')
    render(<UnsavedDrafts daemonId="d" />)
    await waitFor(() => expect(button().textContent).toBe('1 unsaved'))
    fireEvent.click(button())
    const discard = within(popover()).getByRole('button', { name: 'Discard All' })
    act(() => (how === 'with the focus in it' ? discard : popover()).focus())
    fireEvent.click(discard)
    const cancel = await screen.findByTestId('drafts-discard-all-cancel')
    // The dialog's own focus is no focus leaving the list.
    expect(document.activeElement).toBe(cancel)
    expect(popover()).toBeTruthy()
    fireEvent.click(cancel)
    expect(document.activeElement).toBe(how === 'with the focus in it' ? discard : popover())
    fireEvent.keyDown(document.activeElement!, { key: 'Escape' })
    expect(screen.queryByRole('dialog', { name: 'Unsaved presets' })).toBeNull()
    expect(document.activeElement).toBe(button())
  })

  it('with the keymap, Esc answers the [Discard All] question first, and the next Esc closes the list', async () => {
    const release = installKeybindings(fakeKeybindingsClient().client)
    try {
      dirty('team/a.yaml')
      render(<UnsavedDrafts daemonId="d" />)
      await waitFor(() => expect(button().textContent).toBe('1 unsaved'))
      fireEvent.click(button())
      fireEvent.click(within(popover()).getByRole('button', { name: 'Discard All' }))
      const question = await screen.findByRole('alertdialog')
      expect(question.contains(document.activeElement)).toBe(true)
      fireEvent.keyDown(document.activeElement!, { key: 'Escape' })
      expect(screen.queryByRole('alertdialog')).toBeNull()
      expect(shell.callsOf('draft_discard_all')).toEqual([])
      expect(popover().contains(document.activeElement)).toBe(true)
      fireEvent.keyDown(document.activeElement!, { key: 'Escape' })
      expect(screen.queryByRole('dialog', { name: 'Unsaved presets' })).toBeNull()
      expect(document.activeElement).toBe(button())
    } finally {
      release()
    }
  })

  it('the [Discard All] question is above the list it asks about', async () => {
    dirty('team/a.yaml')
    render(<UnsavedDrafts daemonId="d" />)
    await waitFor(() => expect(button().textContent).toBe('1 unsaved'))
    fireEvent.click(button())
    fireEvent.click(within(popover()).getByRole('button', { name: 'Discard All' }))
    const question = await screen.findByTestId('drafts-discard-all-overlay')
    expect(Number(question.style.zIndex)).toBeGreaterThan(Number(popover().style.zIndex))
  })

  it.each(['confirmed', 'cancelled after the last draft went by itself'])('with its button gone too, the focus goes to what the head names: [Discard All] %s', async how => {
    vi.useFakeTimers({ toFake: ['performance'] })
    dirty('team/a.yaml')
    render(
      <div className="engram-slot-frame" data-slot-id="s1">
        <div tabIndex={-1}>
          <UnsavedDrafts daemonId="d" focusFallback={() => screen.getByTestId('tree')} />
          <div data-testid="tree" tabIndex={0} />
        </div>
      </div>,
    )
    await waitFor(() => expect(button().textContent).toBe('1 unsaved'))
    fireEvent.click(button())
    const discard = within(popover()).getByRole('button', { name: 'Discard All' })
    act(() => discard.focus())
    fireEvent.click(discard)
    const confirm = await screen.findByTestId('drafts-discard-all-confirm')
    if (how === 'confirmed') fireEvent.click(confirm)
    else {
      shell.emit('drafts:changed', { daemon_id: 'd', path: 'team/a.yaml', dirty: false, saving: false })
      await waitFor(() => expect(screen.queryByTestId('drafts-unsaved')).toBeNull())
      expect(screen.getByRole('alertdialog').contains(document.activeElement)).toBe(true)
      fireEvent.click(screen.getByTestId('drafts-discard-all-cancel'))
    }
    await waitFor(() => expect(screen.queryByTestId('drafts-unsaved')).toBeNull())
    await waitFor(() => expect(document.activeElement).toBe(screen.getByTestId('tree')))
  })

  it('a list whose last draft went does not open by itself for the next one', async () => {
    dirty('team/a.yaml')
    render(<UnsavedDrafts daemonId="d" />)
    await waitFor(() => expect(button().textContent).toBe('1 unsaved'))
    fireEvent.click(button())
    shell.emit('drafts:changed', { daemon_id: 'd', path: 'team/a.yaml', dirty: false, saving: false })
    await waitFor(() => expect(screen.queryByTestId('drafts-unsaved')).toBeNull())
    shell.emit('drafts:changed', { daemon_id: 'd', path: 'team/b.yaml', dirty: true, saving: false })
    await waitFor(() => expect(button().textContent).toBe('1 unsaved'))
    expect(screen.queryByRole('dialog', { name: 'Unsaved presets' })).toBeNull()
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

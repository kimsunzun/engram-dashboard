import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { installFakeDraftShell, removeFakeDraftShell, type FakeDraftShell } from '../../api/testing/fakeDraftShell'
import '../../commands/slotCommands'
import '../../commands/tabCommands'
import { run, runAsHuman } from '../../commands/registry'
import { useViewStore } from '../../store/viewStore'
import { beforeClosing, closeAsking, resetDraftQuestionForTest, tabCanvas } from './draftClose'
import DraftQuestionHost from './DraftQuestionHost'
import { sendDraftMap, useUnsavedTabs } from './draftViews'
import { entryArgs, type DraftLists } from './presetDraft'
import { PresetDraftBinding } from './presetDraftBinding'
import QuitHeldQuestion from './QuitHeldQuestion'

const P = 'team/p.yaml'
const Q = 'team/q.yaml'
const lists = (skills: string[]): DraftLists => ({
  presets: [],
  instructions: [],
  skills: skills.map(path => ({ path, backend: null })),
  hooks: [],
  settings: [],
  folders: [],
})

let shell: FakeDraftShell
const started: PresetDraftBinding[] = []

/** A bound view of `path` drawn inside a new element of the document. */
async function view(path: string): Promise<{ binding: PresetDraftBinding; element: HTMLElement }> {
  const element = document.createElement('div')
  document.body.append(element)
  const binding = new PresetDraftBinding('d', path, { reread: () => {}, element: () => element })
  binding.start()
  started.push(binding)
  await waitFor(() => expect(binding.getState().open).toBe(true))
  return { binding, element }
}

async function edit(binding: PresetDraftBinding) {
  binding.edit({ type: 'remove', section: 'skills', index: 0 })
  await waitFor(() => expect(shell.entry('d', binding.path)!.current).toEqual(entryArgs(binding.getState().view.history[binding.getState().view.history.length - 1])))
}

const dialog = () => screen.queryByRole('alertdialog')

beforeEach(() => {
  shell = installFakeDraftShell()
  shell.put('d', P, entryArgs(lists(['team/a', 'team/b'])))
  shell.put('d', Q, entryArgs(lists(['team/c'])))
})

afterEach(() => {
  for (const binding of started.splice(0)) binding.stop()
  cleanup()
  resetDraftQuestionForTest()
  removeFakeDraftShell()
  document.body.innerHTML = ''
})

describe('the close question (ADR-0338 decision 10)', () => {
  it('a scope with no dirty draft closes in the same turn, asking nothing', async () => {
    const { element } = await view(P)
    expect(beforeClosing(element)).toBe(true)
    expect(beforeClosing(null)).toBe(true)
  })

  it('asks once per dirty draft inside what closes, also when another view outside still shows it; [Cancel] stops the close', async () => {
    render(<DraftQuestionHost />)
    const a = await view(P)
    const b = await view(P)
    const c = await view(Q)
    await edit(a.binding)
    await edit(c.binding)
    const scope = document.createElement('div')
    document.body.append(scope)
    scope.append(a.element, c.element)
    const go = beforeClosing(scope) as Promise<boolean>
    await waitFor(() => expect(dialog()!.textContent).toContain('Save changes to p?'))
    fireEvent.click(screen.getByTestId('draft-close-alternative'))
    await waitFor(() => expect(dialog()!.textContent).toContain('Save changes to q?'))
    fireEvent.click(screen.getByTestId('draft-close-cancel'))
    await expect(go).resolves.toBe(false)
    expect(shell.callsOf('draft_revert')).toEqual([{ daemonId: 'd', path: P }])
    // b, outside the scope, showed p too — it was asked about all the same (R7: no last-view exception).
    expect(b.element.isConnected).toBe(true)
  })

  it('[Save] closes when the shell saved what was shown; [Don\'t save] reverts and closes', async () => {
    render(<DraftQuestionHost />)
    const a = await view(P)
    await edit(a.binding)
    const go = beforeClosing(a.element) as Promise<boolean>
    await waitFor(() => expect(dialog()).not.toBeNull())
    fireEvent.click(screen.getByTestId('draft-close-confirm'))
    await expect(go).resolves.toBe(true)
    expect(shell.callsOf('draft_save')).toEqual([{ daemonId: 'd', path: P }])
    expect(a.binding.dirty).toBe(false)
  })

  it('[Save] keeps the view open when another view edited during the save, and when the save failed — the failure shows in that view only', async () => {
    render(<DraftQuestionHost />)
    const a = await view(P)
    const other = await view(P)
    await edit(a.binding)
    let finish: (rev: string) => void = () => {}
    shell.save = () => new Promise(resolve => (finish = resolve))
    const go = beforeClosing(a.element) as Promise<boolean>
    await waitFor(() => expect(dialog()).not.toBeNull())
    fireEvent.click(screen.getByTestId('draft-close-confirm'))
    await waitFor(() => expect(shell.callsOf('draft_save')).toHaveLength(1))
    other.binding.edit({ type: 'remove', section: 'skills', index: 0 })
    await waitFor(() => expect(shell.callsOf('draft_write')).toHaveLength(2))
    await act(async () => finish('r2'))
    await expect(go).resolves.toBe(false)

    vi.spyOn(console, 'warn').mockImplementation(() => {})
    shell.save = async () => {
      throw new Error('link lost')
    }
    const again = beforeClosing(a.element) as Promise<boolean>
    await waitFor(() => expect(dialog()).not.toBeNull())
    fireEvent.click(screen.getByTestId('draft-close-confirm'))
    await expect(again).resolves.toBe(false)
    expect(a.binding.getState().saveFailure).toBe('the save may not have completed — save again to be sure')
    expect(other.binding.getState().saveFailure).toBeNull()
  })
})

describe('a structural reply this window got', () => {
  it('goes to the shell, and its map is applied here from the answer — before the notice', async () => {
    const a = await view(P)
    await edit(a.binding)
    const answer = await sendDraftMap('d', { mapping: [{ from: 'team/b', to: 'team/z', exact: true }], removed: [], written: [], trashed: [] })
    expect(answer.map.mapping).toEqual([{ from: 'team/b', to: 'team/z', exact: true }])
    const history = a.binding.getState().view.history.map(l => l.skills.map(s => s.path))
    expect(history).toEqual([
      ['team/a', 'team/z'],
      ['team/z'],
    ])
  })
})

describe('the held quit (ADR-0525 · ADR-0338 decision 10)', () => {
  const hold = (saving = false) => ({ hold: 7, drafts: [{ daemon_id: 'd', path: P, saving }] })

  it('asks for each held draft still dirty, read on mount; a failed [Save] shows in the question; [Don\'t save] reverts it', async () => {
    const a = await view(P)
    await edit(a.binding)
    shell.quitHeld = hold()
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    shell.save = async () => {
      throw new Error('link lost')
    }
    render(<QuitHeldQuestion />)
    await waitFor(() => expect(dialog()!.textContent).toContain('Save changes to p?'))
    fireEvent.click(screen.getByTestId('quit-held-confirm'))
    await waitFor(() => expect(screen.getByRole('alert').textContent).toBe('Last save failed: the save may not have completed — save again to be sure'))
    fireEvent.click(screen.getByTestId('quit-held-alternative'))
    await waitFor(() => expect(dialog()).toBeNull())
    expect(shell.callsOf('draft_revert')).toEqual([{ daemonId: 'd', path: P }])
    expect(shell.callsOf('draft_quit_cancel')).toEqual([])
  })

  it('[Cancel] ends that hold by its id', async () => {
    const a = await view(P)
    await edit(a.binding)
    render(<QuitHeldQuestion />)
    await act(async () => shell.emit('drafts:quit-held', hold()))
    await waitFor(() => expect(dialog()).not.toBeNull())
    fireEvent.click(screen.getByTestId('quit-held-cancel'))
    await waitFor(() => expect(shell.callsOf('draft_quit_cancel')).toEqual([{ hold: 7 }]))
    expect(dialog()).toBeNull()
  })

  it('a draft still saving shows "still saving" with [Cancel] only; once its save settles still dirty, the question comes', async () => {
    const a = await view(P)
    await edit(a.binding)
    let finish: (rev: string) => void = () => {}
    shell.save = () => new Promise(resolve => (finish = resolve))
    void a.binding.save()
    await waitFor(() => expect(shell.entry('d', P)!.saving).toBe(true))
    // Another edit during the save: it settles still dirty.
    a.binding.edit({ type: 'remove', section: 'skills', index: 0 })
    render(<QuitHeldQuestion />)
    await act(async () => shell.emit('drafts:quit-held', hold(true)))
    await waitFor(() => expect(screen.getByText('p is still saving…')).toBeTruthy())
    expect(screen.queryByTestId('quit-held-confirm')).toBeNull()
    expect(screen.getByTestId('quit-held-saving-cancel')).toBeTruthy()
    await act(async () => finish('r2'))
    await waitFor(() => expect(screen.getByTestId('quit-held-confirm')).toBeTruthy())
  })
})

describe('the close gestures', () => {
  /** `element` moved inside a new element carrying `attrs` in the document. */
  function wrap(element: HTMLElement, attrs: Record<string, string>): HTMLElement {
    const outer = document.createElement('div')
    for (const [name, value] of Object.entries(attrs)) outer.setAttribute(name, value)
    document.body.append(outer)
    outer.append(element)
    return outer
  }

  it("a person's slot close asks first and [Cancel] keeps the slot; the LLM's slot.close closes without asking", async () => {
    render(<DraftQuestionHost />)
    const closeSlot = vi.fn(async () => {})
    useViewStore.setState({ closeSlot })
    const a = await view(P)
    await edit(a.binding)
    wrap(a.element, { 'data-slot-id': 's1' })
    const human = runAsHuman('slot.close', { viewId: 'v1', slotId: 's1' })
    await waitFor(() => expect(dialog()).not.toBeNull())
    fireEvent.click(screen.getByTestId('draft-close-cancel'))
    await human
    expect(closeSlot).not.toHaveBeenCalled()
    await run('slot.close', { viewId: 'v1', slotId: 's1' })
    expect(closeSlot).toHaveBeenCalledWith('v1', 's1')
    expect(dialog()).toBeNull()
  })

  it("a person's ✕ of this pop-out asks about every dirty draft in it; main's ✕ (hide) does not ask", async () => {
    render(<DraftQuestionHost />)
    const controlWindow = vi.fn(async () => ({ close: null }))
    useViewStore.setState({ controlWindow } as never)
    const a = await view(P)
    await edit(a.binding)
    window.location.hash = '#/popup?window=slot-popup-1'
    try {
      const human = runAsHuman('window.close', { window: 'slot-popup-1' })
      await waitFor(() => expect(dialog()!.textContent).toContain('Save changes to p?'))
      fireEvent.click(screen.getByTestId('draft-close-alternative'))
      await human
      expect(controlWindow).toHaveBeenCalledWith('slot-popup-1', 'close', false, 'user')
    } finally {
      window.location.hash = ''
    }
    await edit(a.binding)
    controlWindow.mockClear()
    await runAsHuman('window.close', { window: 'main' })
    expect(dialog()).toBeNull()
    expect(controlWindow).toHaveBeenCalledWith('main', 'close', false, 'user')
  })

  it('a tab ✕ asks about the drafts its canvas shows; the dot marks that tab', async () => {
    render(<DraftQuestionHost />)
    const a = await view(P)
    await edit(a.binding)
    wrap(a.element, { 'data-testid': 'tab-canvas', 'data-view-id': 't1' })
    const close = vi.fn()
    const asked = closeAsking(tabCanvas('t1'), close) as Promise<unknown>
    await waitFor(() => expect(dialog()).not.toBeNull())
    fireEvent.click(screen.getByTestId('draft-close-cancel'))
    await asked
    expect(close).not.toHaveBeenCalled()
    // No canvas of that tab here: nothing to ask.
    closeAsking(tabCanvas('t9'), close)
    expect(close).toHaveBeenCalledTimes(1)

    function Dots() {
      return <p data-testid="dots">{[...useUnsavedTabs()].join(',')}</p>
    }
    render(<Dots />)
    await waitFor(() => expect(screen.getByTestId('dots').textContent).toBe('t1'))
  })
})

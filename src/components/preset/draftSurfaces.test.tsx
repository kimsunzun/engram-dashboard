import { clearMocks, mockIPC } from '@tauri-apps/api/mocks'
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { presetDrafts } from '../../api/presetDrafts'
import { installFakeDraftShell, removeFakeDraftShell, type FakeDraftShell } from '../../api/testing/fakeDraftShell'
import '../../commands/slotCloseCommands'
import '../../commands/slotCommands'
import '../../commands/tabCommands'
import { run, runAsHuman } from '../../commands/registry'
import { askedLeave, confirmLeave, register as registerPanel } from '../../slots/settings/leaveCheck'
import LeavePrompt from '../../slots/settings/LeavePrompt'
import { useViewStore, type CachedView } from '../../store/viewStore'
import { SHOW_AFTER_MS } from '../ui/daemonWait'
import { MODAL_GUARD_MS } from '../ui/Modal'
import { closeAsking, giveUpClose, tabCanvas, type CloseScope } from './draftClose'
import DraftQuestionHost from './DraftQuestionHost'
import { sendDraftMap, useUnsavedTabs } from './draftViews'
import { entryArgs, shownLists, type DraftLists } from './presetDraft'
import { PresetDraftBinding } from './presetDraftBinding'
import QuitHeldQuestion, { HOLD_LIST_RETRY_MS } from './QuitHeldQuestion'
import { uuidOf } from '../../commands/testing/uuidOf'

const [OTHER, PS1, S1, S2, T1, T9, V1] = ['other', 'ps1', 's1', 's2', 't1', 't9', 'v1'].map(uuidOf)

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

/** Runs every timer due within `ms` and the work after it. */
const advance = (ms: number) => act(async () => void (await vi.advanceTimersByTimeAsync(ms)))

/** Runs what is due now until `check` passes. The clock is the test's: only `advance` ends a dialog's hold. */
async function waitFor(check: () => void): Promise<void> {
  for (let turn = 0; ; turn++) {
    try {
      check()
      return
    } catch (e) {
      if (turn === 50) throw e
    }
    await advance(0)
  }
}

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

/** Whether a person's close of `scope` runs: `true` = at once, in the same turn. */
function beforeClosing(scope: CloseScope): true | Promise<boolean> {
  const go = closeAsking<true>(scope, () => true)
  return go === true ? true : Promise.resolve(go).then(ran => ran === true)
}

const dialog = () => screen.queryByRole('alertdialog')
const isOff = (testId: string) => screen.getByTestId(testId).getAttribute('aria-disabled') === 'true'

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'performance'] })
  shell = installFakeDraftShell()
  shell.put('d', P, entryArgs(lists(['team/a', 'team/b'])))
  shell.put('d', Q, entryArgs(lists(['team/c'])))
})

afterEach(() => {
  for (const binding of started.splice(0)) binding.stop()
  cleanup()
  giveUpClose()
  removeFakeDraftShell()
  document.body.innerHTML = ''
  vi.useRealTimers()
})

describe('the close question (ADR-0338 decision 10)', () => {
  it('a scope with no dirty draft closes in the same turn, asking nothing', async () => {
    const { element } = await view(P)
    expect(beforeClosing(element)).toBe(true)
    expect(beforeClosing(null)).toBe(true)
  })

  it('asks once per dirty draft inside what closes — two views of one draft there are one question — also when a view outside still shows it; [Cancel] stops the close', async () => {
    render(<DraftQuestionHost />)
    const a = await view(P)
    const b = await view(P)
    const c = await view(Q)
    const outside = await view(P)
    await edit(a.binding)
    await edit(c.binding)
    await waitFor(() => expect(b.binding.dirty && outside.binding.dirty).toBe(true))
    const scope = document.createElement('div')
    document.body.append(scope)
    scope.append(a.element, b.element, c.element)
    const go = beforeClosing(scope) as Promise<boolean>
    await waitFor(() => expect(dialog()!.textContent).toContain('Save changes to p?'))
    fireEvent.click(screen.getByTestId('draft-close-alternative'))
    await waitFor(() => expect(dialog()!.textContent).toContain('Save changes to q?'))
    // The next question is held for its first second, [Cancel] too (ADR-0547).
    await advance(MODAL_GUARD_MS)
    fireEvent.click(screen.getByTestId('draft-close-cancel'))
    await expect(go).resolves.toBe(false)
    expect(shell.callsOf('draft_revert')).toEqual([{ daemonId: 'd', path: P }])
    // `outside` showed p too — it was asked about all the same (R7: no last-view exception).
    expect(outside.element.isConnected).toBe(true)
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

  it('[Save] keeps the question up with why when another view edited during the save, and when the save failed — the failure shows in that view only', async () => {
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
    await waitFor(() => expect(screen.getByRole('alert').textContent).toBe('Saved, but the changes made during the save are not saved yet'))

    vi.spyOn(console, 'warn').mockImplementation(() => {})
    shell.save = async () => {
      throw new Error('link lost')
    }
    await advance(MODAL_GUARD_MS)
    fireEvent.click(screen.getByTestId('draft-close-confirm'))
    await waitFor(() =>
      expect(screen.getByRole('alert').textContent).toBe('Last save failed: the save may not have completed — save again to be sure'),
    )
    expect(a.binding.getState().saveFailure).toBe('the save may not have completed — save again to be sure')
    expect(other.binding.getState().saveFailure).toBeNull()
    await advance(MODAL_GUARD_MS)
    fireEvent.click(screen.getByTestId('draft-close-cancel'))
    await expect(go).resolves.toBe(false)
  })

  it('every [Save] that stops the close says why in the question — a save already out (busy), a change the shell refused — and nothing to save closes', async () => {
    render(<DraftQuestionHost />)
    const a = await view(P)
    await edit(a.binding)
    let finish: (rev: string) => void = () => {}
    shell.save = () => new Promise(resolve => (finish = resolve))
    const first = a.binding.save()
    await waitFor(() => expect(shell.callsOf('draft_save')).toHaveLength(1))
    const go = beforeClosing(a.element) as Promise<boolean>
    await waitFor(() => expect(dialog()).not.toBeNull())
    fireEvent.click(screen.getByTestId('draft-close-confirm'))
    await waitFor(() => expect(screen.getByRole('alert').textContent).toBe('Last save failed: a save of this preset is under way'))
    await act(async () => finish('r2'))
    await first

    vi.spyOn(console, 'error').mockImplementation(() => {})
    shell.save = async () => 'r3'
    shell.refuseNext('draft_write', 'invalid-argument', 'too many items', 2)
    a.binding.edit({ type: 'remove', section: 'skills', index: 0 })
    await waitFor(() => expect(a.binding.getState().failure).toBe('too many items'))
    await advance(MODAL_GUARD_MS)
    fireEvent.click(screen.getByTestId('draft-close-confirm'))
    await waitFor(() => expect(screen.getByRole('alert').textContent).toBe('Last save failed: too many items'))
    expect(shell.callsOf('draft_save')).toHaveLength(1)

    // Another view saved meanwhile: nothing left to save, and the close goes on.
    const lists = shownLists(a.binding.getState().view)!
    shell.entry('d', P)!.current = entryArgs(lists)
    shell.entry('d', P)!.baseline = entryArgs(lists)
    await advance(MODAL_GUARD_MS)
    fireEvent.click(screen.getByTestId('draft-close-confirm'))
    await expect(go).resolves.toBe(true)
  })
})

describe('a structural reply this window got', () => {
  // A folder prefix row: applied twice it would nest the folder twice.
  const map = { mapping: [{ from: 'team', to: 'team/sub', exact: false }], removed: [], removedExact: [], written: [], trashed: [] }
  const history = (binding: PresetDraftBinding) => binding.getState().view.history.map(l => l.skills.map(s => s.path))

  it('goes to the shell, and its map is applied here from the answer when the answer comes before the notice — once', async () => {
    const a = await view(P)
    await edit(a.binding)
    shell.holdEvents = true
    const answer = await sendDraftMap('d', map)
    expect(answer.map.mapping).toEqual(map.mapping)
    expect(history(a.binding)).toEqual([['team/sub/a', 'team/sub/b'], ['team/sub/b']])
    await act(async () => shell.releaseEvents())
    expect(shell.sent.some(s => s.event === 'preset-draft:updated' && (s.payload as { map: unknown }).map !== null)).toBe(true)
    expect(history(a.binding)).toEqual([['team/sub/a', 'team/sub/b'], ['team/sub/b']])
  })

  it('applies the map from the notice when the notice comes before the answer — and not again from the answer', async () => {
    const a = await view(P)
    await edit(a.binding)
    const release = shell.holdAnswer('draft_apply_map')
    const sent = sendDraftMap('d', map)
    await waitFor(() => expect(history(a.binding)).toEqual([['team/sub/a', 'team/sub/b'], ['team/sub/b']]))
    release()
    await sent
    expect(history(a.binding)).toEqual([['team/sub/a', 'team/sub/b'], ['team/sub/b']])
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
    await advance(MODAL_GUARD_MS)
    const shown = dialog()
    fireEvent.click(screen.getByTestId('quit-held-confirm'))
    await waitFor(() => expect(screen.getByRole('alert').textContent).toBe('Last save failed: the save may not have completed — save again to be sure'))
    // The same question with a line under it: the same dialog, its first second not held again.
    expect(dialog()).toBe(shown)
    expect(isOff('quit-held-alternative')).toBe(false)
    fireEvent.click(screen.getByTestId('quit-held-alternative'))
    await waitFor(() => expect(dialog()).toBeNull())
    expect(shell.callsOf('draft_revert')).toEqual([{ daemonId: 'd', path: P }])
    expect(shell.callsOf('draft_quit_cancel')).toEqual([])
  })

  it('a double click on an answer does not answer the next held draft: its buttons are held', async () => {
    const a = await view(P)
    const b = await view(Q)
    await edit(a.binding)
    await edit(b.binding)
    shell.quitHeld = { hold: 7, drafts: [P, Q].map(path => ({ daemon_id: 'd', path, saving: false })) }
    render(<QuitHeldQuestion />)
    await waitFor(() => expect(dialog()!.textContent).toContain('Save changes to p?'))
    await advance(MODAL_GUARD_MS)
    fireEvent.click(screen.getByTestId('quit-held-alternative'))
    await waitFor(() => expect(dialog()!.textContent).toContain('Save changes to q?'))
    fireEvent.click(screen.getByTestId('quit-held-alternative'))
    await advance(0)
    expect(shell.callsOf('draft_revert')).toEqual([{ daemonId: 'd', path: P }])
    expect(b.binding.dirty).toBe(true)
    await advance(MODAL_GUARD_MS)
    fireEvent.click(screen.getByTestId('quit-held-alternative'))
    await waitFor(() => expect(dialog()).toBeNull())
    expect(shell.callsOf('draft_revert')).toHaveLength(2)
  })

  it('drafts of one path from two daemons are two questions: a double click on an answer does not answer the second', async () => {
    const edited = entryArgs(lists(['team/a']))
    const baseline = entryArgs(lists(['team/a', 'team/b']))
    shell.put('d', P, edited, { baseline })
    shell.put('e', P, edited, { baseline })
    shell.quitHeld = { hold: 7, drafts: ['d', 'e'].map(daemon_id => ({ daemon_id, path: P, saving: false })) }
    render(<QuitHeldQuestion />)
    await waitFor(() => expect(shell.callsOf('draft_list')).toHaveLength(2))
    await advance(MODAL_GUARD_MS)
    fireEvent.click(screen.getByTestId('quit-held-alternative'))
    await waitFor(() => expect(shell.callsOf('draft_revert')).toHaveLength(1))
    await advance(0)
    expect(dialog()!.textContent).toContain('Save changes to p?')
    fireEvent.click(screen.getByTestId('quit-held-alternative'))
    await advance(0)
    expect(shell.callsOf('draft_revert')).toEqual([{ daemonId: 'd', path: P }])
    await advance(MODAL_GUARD_MS)
    fireEvent.click(screen.getByTestId('quit-held-alternative'))
    await waitFor(() => expect(dialog()).toBeNull())
    expect(shell.callsOf('draft_revert')).toEqual([
      { daemonId: 'd', path: P },
      { daemonId: 'e', path: P },
    ])
  })

  it('[Cancel] ends that hold by its id — the question goes once the shell answered; a cancel that did not reach it stays with why', async () => {
    const a = await view(P)
    await edit(a.binding)
    shell.quitHeld = hold()
    render(<QuitHeldQuestion />)
    await waitFor(() => expect(dialog()).not.toBeNull())
    vi.spyOn(console, 'error').mockImplementation(() => {})
    shell.refuseNext('draft_quit_cancel', 'ipc', 'the shell did not answer')
    await advance(MODAL_GUARD_MS)
    fireEvent.click(screen.getByTestId('quit-held-cancel'))
    await waitFor(() => expect(screen.getByRole('alert').textContent).toBe('The quit could not be cancelled: the shell did not answer'))
    expect(dialog()).not.toBeNull()
    const release = shell.holdAnswer('draft_quit_cancel')
    fireEvent.click(screen.getByTestId('quit-held-cancel'))
    await waitFor(() => expect(shell.callsOf('draft_quit_cancel')).toEqual([{ hold: 7 }, { hold: 7 }]))
    expect(dialog()).not.toBeNull()
    release()
    await waitFor(() => expect(dialog()).toBeNull())
  })

  it('asks from the hold at once while the first draft_list fails, and reads the list again until it reads', async () => {
    // Dirty in the shell, with no view in this window: nothing here read the list before the hold.
    shell.put('d', P, entryArgs(lists(['team/a'])), { baseline: entryArgs(lists(['team/a', 'team/b'])) })
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
    try {
      vi.spyOn(console, 'error').mockImplementation(() => {})
      shell.refuseNext('draft_list', 'ipc', 'no answer')
      shell.quitHeld = hold()
      render(<QuitHeldQuestion />)
      const step = async (ms = 0) => act(async () => void (await vi.advanceTimersByTimeAsync(ms)))
      for (let i = 0; i < 20 && dialog() === null; i++) await step()
      expect(dialog()!.textContent).toContain('Save changes to p?')
      expect(shell.callsOf('draft_list')).toHaveLength(1)
      await step(HOLD_LIST_RETRY_MS - 1)
      expect(shell.callsOf('draft_list')).toHaveLength(1)
      await step(1)
      expect(shell.callsOf('draft_list')).toHaveLength(2)
      await step(HOLD_LIST_RETRY_MS)
      expect(shell.callsOf('draft_list')).toHaveLength(2)
      expect(dialog()!.textContent).toContain('Save changes to p?')
    } finally {
      vi.useRealTimers()
    }
  })

  it('a [Save] that wrote an earlier snapshot keeps the question with why; [Don\'t save] reaches this window\'s view, which reads its preset again', async () => {
    const reread = vi.fn()
    const element = document.createElement('div')
    document.body.append(element)
    const a = new PresetDraftBinding('d', P, { reread, element: () => element })
    a.start()
    started.push(a)
    await waitFor(() => expect(a.getState().open).toBe(true))
    reread.mockClear()
    await edit(a)
    shell.quitHeld = hold()
    let finish: (rev: string) => void = () => {}
    shell.save = () => new Promise(resolve => (finish = resolve))
    render(<QuitHeldQuestion />)
    await waitFor(() => expect(dialog()).not.toBeNull())
    await advance(MODAL_GUARD_MS)
    const shown = dialog()
    fireEvent.click(screen.getByTestId('quit-held-confirm'))
    await waitFor(() => expect(shell.entry('d', P)!.saving).toBe(true))
    a.edit({ type: 'remove', section: 'skills', index: 0 })
    await waitFor(() => expect(shell.callsOf('draft_write')).toHaveLength(2))
    // Its own save: the question stays up and says what happens next.
    expect(screen.getByRole('status').textContent).toBe('The app quits once the save is through, or asks again if it does not go through.')
    expect(dialog()).toBe(shown)
    expect(['quit-held-confirm', 'quit-held-alternative', 'quit-held-cancel'].map(isOff)).toEqual([true, true, false])
    await act(async () => finish('r2'))
    await waitFor(() => expect(screen.getByRole('alert').textContent).toBe('Saved, but the changes made during the save are not saved yet'))
    expect(dialog()).toBe(shown)
    // The shell mirrors a revert to the window that sent it only when it holds a second view: the answer goes to this one.
    fireEvent.click(screen.getByTestId('quit-held-alternative'))
    await waitFor(() => expect(dialog()).toBeNull())
    await waitFor(() => expect(a.dirty).toBe(false))
    expect(reread).toHaveBeenCalledTimes(1)
  })

  it('a save another window started first turns [Save] and [Don\'t save] off while it runs: nothing is discarded under it', async () => {
    const a = await view(P)
    await edit(a.binding)
    shell.quitHeld = hold()
    render(<QuitHeldQuestion />)
    await waitFor(() => expect(dialog()).not.toBeNull())
    await advance(MODAL_GUARD_MS)
    let finish: (rev: string) => void = () => {}
    shell.save = () => new Promise(resolve => (finish = resolve))
    // Both saves are asked for in one turn: the shell takes the other one and refuses this question's as busy.
    void presetDrafts.save('d', P)
    fireEvent.click(screen.getByTestId('quit-held-confirm'))
    await waitFor(() => expect(screen.getByRole('alert').textContent).toContain('a save of this preset is under way'))
    expect(['quit-held-confirm', 'quit-held-alternative', 'quit-held-cancel'].map(isOff)).toEqual([true, true, false])
    fireEvent.click(screen.getByTestId('quit-held-alternative'))
    fireEvent.keyDown(screen.getByTestId('quit-held-alternative'), { key: 'Enter' })
    await advance(0)
    expect(shell.callsOf('draft_revert')).toEqual([])
    await act(async () => finish('r2'))
    await waitFor(() => expect(dialog()).toBeNull())
  })

  // ADR-0547: the hold arrives after the shell's last writes, over whatever the person does by then.
  it('comes up by itself: every button and Esc are held for its first second, the focus is on the box, and Enter there answers nothing, before or after', async () => {
    const a = await view(P)
    await edit(a.binding)
    shell.quitHeld = hold()
    render(<QuitHeldQuestion />)
    await waitFor(() => expect(dialog()).not.toBeNull())
    const nothing = async () => {
      expect(document.activeElement).toBe(dialog())
      fireEvent.keyDown(dialog()!, { key: 'Enter' })
      await advance(0)
      expect([shell.callsOf('draft_save'), shell.callsOf('draft_revert'), shell.callsOf('draft_quit_cancel')]).toEqual([[], [], []])
    }
    for (const answer of ['confirm', 'alternative', 'cancel']) fireEvent.click(screen.getByTestId(`quit-held-${answer}`))
    fireEvent.keyDown(dialog()!, { key: 'Escape' })
    await nothing()
    await advance(MODAL_GUARD_MS)
    await nothing()
    fireEvent.click(screen.getByTestId('quit-held-alternative'))
    await waitFor(() => expect(shell.callsOf('draft_revert')).toHaveLength(1))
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
    expect(isOff('quit-held-saving-cancel')).toBe(true)
    expect(document.activeElement).toBe(dialog())
    await advance(MODAL_GUARD_MS)
    expect(isOff('quit-held-saving-cancel')).toBe(false)
    await act(async () => finish('r2'))
    await waitFor(() => expect(screen.getByTestId('quit-held-confirm')).toBeTruthy())
    // A question of its own, in place of what was read.
    expect(isOff('quit-held-confirm')).toBe(true)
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
    wrap(a.element, { 'data-slot-id': S1 })
    const human = runAsHuman('slot.close', { viewId: V1, slotId: S1 })
    await waitFor(() => expect(dialog()).not.toBeNull())
    fireEvent.click(screen.getByTestId('draft-close-cancel'))
    await human
    expect(closeSlot).not.toHaveBeenCalled()
    await run('slot.close', { viewId: V1, slotId: S1 })
    expect(closeSlot).toHaveBeenCalledWith(V1, S1)
    expect(dialog()).toBeNull()
  })

  it("a person's ✕ of this pop-out asks about every dirty draft in it; main's ✕ (hide) does not ask", async () => {
    render(<DraftQuestionHost />)
    const controlWindow = vi.fn(async () => ({ close: null }))
    useViewStore.setState({ controlWindow } as never)
    const a = await view(P)
    const b = await view(Q)
    await edit(a.binding)
    await edit(b.binding)
    window.location.hash = '#/popup?window=slot-popup-1'
    try {
      const human = runAsHuman('window.close', { window: 'slot-popup-1' })
      await waitFor(() => expect(dialog()!.textContent).toContain('Save changes to p?'))
      fireEvent.click(screen.getByTestId('draft-close-alternative'))
      await waitFor(() => expect(dialog()!.textContent).toContain('Save changes to q?'))
      expect(controlWindow).not.toHaveBeenCalled()
      await advance(MODAL_GUARD_MS)
      fireEvent.click(screen.getByTestId('draft-close-confirm'))
      await human
      expect(shell.callsOf('draft_revert')).toEqual([{ daemonId: 'd', path: P }])
      expect(shell.callsOf('draft_save')).toEqual([{ daemonId: 'd', path: Q }])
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

  /** A settings panel with unsaved edits in slot `ps1` of tab `v1`, the only tab of the pop-out `slot-popup-1` as the store knows it. */
  function settingsPanelInPopout(): () => void {
    useViewStore.setState({
      windows: {
        'slot-popup-1': { windowId: 'w-1', number: 2, tabs: [{ id: V1, name: V1, named: true, expanded: false }], active: V1, version: 1 },
      },
      layouts: { [V1]: { layout: { type: 'slot', id: PS1, content: { type: 'empty' } } } as unknown as CachedView },
    })
    const unregister = registerPanel(PS1, {
      commit: () => {},
      hasPendingEdits: () => true,
      inFlight: () => [],
    })
    return () => {
      askedLeave()?.settle(false)
      unregister()
      useViewStore.setState({ windows: {}, layouts: {} })
    }
  }

  // ADR-0512 · ADR-0338 decision 10: the leave seam hands the command the window_id in place of the label.
  it("a person's ✕ of a pop-out the store knows asks about the unsaved settings, then the dirty draft, one at a time; [Cancel] in either keeps the window", async () => {
    render(<DraftQuestionHost />)
    const controlWindow = vi.fn(async () => ({ close: null }))
    useViewStore.setState({ controlWindow } as never)
    const a = await view(P)
    await edit(a.binding)
    const done = settingsPanelInPopout()
    window.location.hash = '#/popup?window=slot-popup-1'
    try {
      const press = () => runAsHuman('window.close', { window: 'slot-popup-1' }) as Promise<unknown>
      const first = press()
      await waitFor(() => expect(askedLeave()).not.toBeNull())
      expect(dialog()).toBeNull()
      act(() => askedLeave()!.settle(false))
      await first
      expect(dialog()).toBeNull()

      const second = press()
      await waitFor(() => expect(askedLeave()).not.toBeNull())
      act(() => askedLeave()!.settle(true))
      await waitFor(() => expect(dialog()!.textContent).toContain('Save changes to p?'))
      expect(askedLeave()).toBeNull()
      fireEvent.click(screen.getByTestId('draft-close-cancel'))
      await second
      expect(controlWindow).not.toHaveBeenCalled()

      const third = press()
      await waitFor(() => expect(askedLeave()).not.toBeNull())
      act(() => askedLeave()!.settle(true))
      await waitFor(() => expect(dialog()).not.toBeNull())
      await advance(MODAL_GUARD_MS)
      fireEvent.click(screen.getByTestId('draft-close-alternative'))
      await third
      expect(controlWindow).toHaveBeenCalledWith('w-1', 'close', false, 'user')
    } finally {
      window.location.hash = ''
      done()
    }
  })

  it("a person's tab.close asks about the unsaved settings, then the dirty draft that tab shows; the LLM's tab.close asks nothing", async () => {
    render(<DraftQuestionHost />)
    const closeTab = vi.fn(async () => {})
    useViewStore.setState({ closeTab } as never)
    const a = await view(P)
    await edit(a.binding)
    wrap(a.element, { 'data-testid': 'tab-canvas', 'data-view-id': V1 })
    const done = settingsPanelInPopout()
    try {
      const human = runAsHuman('tab.close', { window: 'main', view: V1 }) as Promise<unknown>
      await waitFor(() => expect(askedLeave()).not.toBeNull())
      expect(dialog()).toBeNull()
      act(() => askedLeave()!.settle(true))
      await waitFor(() => expect(dialog()).not.toBeNull())
      fireEvent.click(screen.getByTestId('draft-close-cancel'))
      await human
      expect(closeTab).not.toHaveBeenCalled()
      await run('tab.close', { window: 'main', view: V1 })
      expect(closeTab).toHaveBeenCalledWith('main', V1)
      expect(dialog()).toBeNull()
      expect(askedLeave()).toBeNull()
    } finally {
      done()
    }
  })

  it.each([
    ['one of two slots', 'the slot', [S1, S2]],
    ['the only slot', 'the tab', [S1]],
  ])("a person's slot.closeOrTab on %s asks about the draft first, [Cancel] keeps it, going on closes %s; the LLM's asks nothing", async (_where, what, slots) => {
    render(<DraftQuestionHost />)
    const closeSlot = vi.fn(async () => {})
    const closeTab = vi.fn(async () => {})
    useViewStore.setState({ closeSlot, closeTab } as never)
    const leaf = (id: string) => ({ type: 'slot', id, content: { type: 'empty' } })
    mockIPC(cmd => {
      if (cmd === 'get_view') return { layout: slots.length === 1 ? leaf(slots[0]) : { type: 'split', a: leaf(slots[0]), b: leaf(slots[1]) } }
      if (cmd === 'list_tabs') return { label: 'main', tabs: [{ id: V1 }], active: V1 }
      throw new Error(`unexpected invoke ${cmd}`)
    })
    try {
      const [closed, kept] = what === 'the tab' ? [closeTab, closeSlot] : [closeSlot, closeTab]
      const sent = what === 'the tab' ? ['main', V1] : [V1, S1]
      const a = await view(P)
      await edit(a.binding)
      wrap(wrap(a.element, { 'data-slot-id': S1 }), { 'data-testid': 'tab-canvas', 'data-view-id': V1 })
      const press = () => runAsHuman('slot.closeOrTab', { viewId: V1, slotId: S1 }) as Promise<unknown>

      const first = press()
      await waitFor(() => expect(dialog()!.textContent).toContain('Save changes to p?'))
      fireEvent.click(screen.getByTestId('draft-close-cancel'))
      await first
      expect(closed).not.toHaveBeenCalled()

      await run('slot.closeOrTab', { viewId: V1, slotId: S1 })
      expect(closed).toHaveBeenCalledTimes(1)
      expect(dialog()).toBeNull()

      const second = press()
      await waitFor(() => expect(dialog()).not.toBeNull())
      expect(closed).toHaveBeenCalledTimes(1)
      await advance(MODAL_GUARD_MS)
      fireEvent.click(screen.getByTestId('draft-close-alternative'))
      await second
      expect(shell.callsOf('draft_revert')).toEqual([{ daemonId: 'd', path: P }])
      expect(closed).toHaveBeenCalledTimes(2)
      expect(closed).toHaveBeenLastCalledWith(...sent)
      expect(kept).not.toHaveBeenCalled()
    } finally {
      clearMocks()
    }
  })

  // The tab ✕ itself goes through WindowLayout's click wiring (WindowLayout.test).
  it('a tab with no canvas here closes without asking; the dot marks the tab showing the draft', async () => {
    const a = await view(P)
    await edit(a.binding)
    wrap(a.element, { 'data-testid': 'tab-canvas', 'data-view-id': T1 })
    const close = vi.fn()
    closeAsking(tabCanvas(T9), close)
    expect(close).toHaveBeenCalledTimes(1)

    function Dots() {
      return <p data-testid="dots">{[...useUnsavedTabs()].join(',')}</p>
    }
    render(<Dots />)
    await waitFor(() => expect(screen.getByTestId('dots').textContent).toBe(T1))
  })
})

describe('one question after another, and the wait of an answer', () => {
  function slot(element: HTMLElement, slotId: string): void {
    const frame = document.createElement('div')
    frame.setAttribute('data-slot-id', slotId)
    document.body.append(frame)
    frame.append(element)
  }

  /** A settings panel in slot `ps1` with an unsaved edit. */
  const settingsPanel = () =>
    registerPanel(PS1, {
      commit: () => {},
      hasPendingEdits: () => true,
      inFlight: () => [],
    })

  /** A slot `s1` showing the dirty draft p, a save that waits for `finish`, and the person's close of it answered [Save]. */
  async function closeWithSaveOut() {
    render(<DraftQuestionHost />)
    const closeSlot = vi.fn(async () => {})
    useViewStore.setState({ closeSlot })
    const a = await view(P)
    await edit(a.binding)
    slot(a.element, S1)
    let finish: (rev: string) => void = () => {}
    let fail: (e: Error) => void = () => {}
    shell.save = () =>
      new Promise((resolve, reject) => {
        finish = resolve
        fail = reject
      })
    const closing = runAsHuman('slot.close', { viewId: V1, slotId: S1 }) as Promise<unknown>
    await waitFor(() => expect(dialog()).not.toBeNull())
    fireEvent.click(screen.getByTestId('draft-close-confirm'))
    await waitFor(() => expect(shell.callsOf('draft_save')).toHaveLength(1))
    return { ...a, closeSlot, closing, finish: (rev: string) => finish(rev), fail: (e: Error) => fail(e) }
  }

  it('a double click on [Leave] of the leave prompt does not answer the draft question after it — click or Enter — until the hold is over', async () => {
    render(
      <>
        <LeavePrompt label="main" />
        <DraftQuestionHost />
      </>,
    )
    const closeSlot = vi.fn(async () => {})
    useViewStore.setState({ closeSlot })
    const a = await view(P)
    await edit(a.binding)
    slot(a.element, PS1)
    const unregister = settingsPanel()
    try {
      const closing = runAsHuman('slot.close', { viewId: V1, slotId: PS1 }) as Promise<unknown>
      await waitFor(() => expect(screen.getByTestId('leave-prompt-overlay')).toBeTruthy())
      fireEvent.click(screen.getByTestId('leave-prompt-leave'))
      await waitFor(() => expect(screen.getByTestId('draft-close-overlay')).toBeTruthy())
      expect([isOff('draft-close-alternative'), isOff('draft-close-confirm'), isOff('draft-close-cancel')]).toEqual([true, true, true])
      fireEvent.click(screen.getByTestId('draft-close-alternative'))
      fireEvent.keyDown(screen.getByTestId('draft-close-confirm'), { key: 'Enter' })
      await advance(MODAL_GUARD_MS - 1)
      fireEvent.click(screen.getByTestId('draft-close-alternative'))
      await advance(0)
      expect(shell.callsOf('draft_revert')).toEqual([])
      expect(shell.callsOf('draft_save')).toEqual([])
      expect(closeSlot).not.toHaveBeenCalled()
      await advance(1)
      fireEvent.click(screen.getByTestId('draft-close-alternative'))
      await closing
      expect(shell.callsOf('draft_revert')).toEqual([{ daemonId: 'd', path: P }])
      expect(closeSlot).toHaveBeenCalledTimes(1)
    } finally {
      unregister()
    }
  })

  it('a double click on an answer does not answer the next draft of the same close', async () => {
    render(<DraftQuestionHost />)
    const a = await view(P)
    const b = await view(Q)
    await edit(a.binding)
    await edit(b.binding)
    const go = beforeClosing('window') as Promise<boolean>
    await waitFor(() => expect(dialog()!.textContent).toContain('Save changes to p?'))
    fireEvent.click(screen.getByTestId('draft-close-alternative'))
    await waitFor(() => expect(dialog()!.textContent).toContain('Save changes to q?'))
    fireEvent.click(screen.getByTestId('draft-close-alternative'))
    fireEvent.keyDown(screen.getByTestId('draft-close-confirm'), { key: 'Enter' })
    await advance(0)
    expect(shell.callsOf('draft_revert')).toEqual([{ daemonId: 'd', path: P }])
    expect(shell.callsOf('draft_save')).toEqual([])
    await advance(MODAL_GUARD_MS)
    fireEvent.click(screen.getByTestId('draft-close-alternative'))
    await expect(go).resolves.toBe(true)
    expect(b.binding.dirty).toBe(false)
  })

  it('a question that comes up on its own is not held', async () => {
    render(<DraftQuestionHost />)
    const a = await view(P)
    await edit(a.binding)
    const go = beforeClosing(a.element) as Promise<boolean>
    await waitFor(() => expect(dialog()).not.toBeNull())
    expect([isOff('draft-close-alternative'), isOff('draft-close-confirm')]).toEqual([false, false])
    fireEvent.click(screen.getByTestId('draft-close-alternative'))
    await expect(go).resolves.toBe(true)
  })

  it('the question stays up while [Save] is out — "Saving…" after 1 s, the way out reads Close — and a second close or settings leave of a person does nothing; the LLM closes at once', async () => {
    const moveSlotToWindow = vi.fn(async () => {})
    const setSlotContent = vi.fn(async () => {})
    useViewStore.setState({
      moveSlotToWindow,
      setSlotContent,
      layouts: { [V1]: { layout: { type: 'slot', id: PS1, content: { type: 'settings', tab: 'pc_link' } } } as unknown as CachedView },
    } as never)
    const unregister = settingsPanel()
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    try {
      const { closing, closeSlot, finish } = await closeWithSaveOut()
      expect(dialog()).not.toBeNull()
      expect([isOff('draft-close-alternative'), isOff('draft-close-confirm')]).toEqual([true, true])
      expect(screen.getByTestId('draft-close-cancel').textContent).toBe('Close')
      expect(screen.getByTestId('draft-close-confirm').textContent).toBe('Save')
      await advance(SHOW_AFTER_MS)
      expect(screen.getByTestId('draft-close-confirm').textContent).toBe('Saving…')

      await runAsHuman('slot.close', { viewId: V1, slotId: S1 })
      await runAsHuman('slot.close', { viewId: V1, slotId: PS1 })
      await runAsHuman('slot.empty', { viewId: V1, slotId: PS1 })
      await runAsHuman('slot.popout', { viewId: V1, slotId: PS1 })
      await runAsHuman('layout.setSlotContent', { viewId: V1, slotId: PS1, content: { type: 'empty' } })
      const direct = vi.fn()
      await closeAsking(null, direct)
      expect(direct).not.toHaveBeenCalled()
      expect(askedLeave()).toBeNull()
      expect([closeSlot, moveSlotToWindow, setSlotContent].map(f => f.mock.calls.length)).toEqual([0, 0, 0])
      expect(shell.callsOf('draft_save')).toHaveLength(1)

      await run('slot.close', { viewId: V1, slotId: OTHER })
      expect(closeSlot.mock.calls).toEqual([[V1, OTHER]])

      finish('r2')
      await closing
      expect(closeSlot.mock.calls).toEqual([
        [V1, OTHER],
        [V1, S1],
      ])
      await waitFor(() => expect(dialog()).toBeNull())
    } finally {
      askedLeave()?.settle(false)
      unregister()
      useViewStore.setState({ layouts: {} })
    }
  })

  it('a save that fails says why in the same dialog, whose buttons act at once, and the slot stays', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    const { closing, closeSlot, fail } = await closeWithSaveOut()
    const shown = dialog()
    fail(new Error('link lost'))
    await waitFor(() => expect(screen.getByRole('alert').textContent).toContain('Last save failed'))
    expect(dialog()).toBe(shown)
    expect(screen.getByTestId('draft-close-cancel').textContent).toBe('Cancel')
    expect(closeSlot).not.toHaveBeenCalled()
    // The same question with a line under it (ADR-0547): not held again.
    expect(isOff('draft-close-alternative')).toBe(false)
    fireEvent.click(screen.getByTestId('draft-close-alternative'))
    await closing
    expect(closeSlot).toHaveBeenCalledTimes(1)
  })

  it('[Close] while the save is out gives the close up: a save that then fails brings no question back', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    const { binding, closing, closeSlot, fail } = await closeWithSaveOut()
    fireEvent.click(screen.getByTestId('draft-close-cancel'))
    await closing
    fail(new Error('link lost'))
    await waitFor(() => expect(binding.getState().saveFailure).not.toBeNull())
    await advance(0)
    expect(dialog()).toBeNull()
    expect(closeSlot).not.toHaveBeenCalled()
  })

  it('[Close] while the save is out gives the close up: the slot stays though the save goes through, and the next close runs', async () => {
    const { binding, closing, closeSlot, finish } = await closeWithSaveOut()
    fireEvent.click(screen.getByTestId('draft-close-cancel'))
    await closing
    await waitFor(() => expect(dialog()).toBeNull())
    finish('r2')
    await waitFor(() => expect(binding.dirty).toBe(false))
    await advance(0)
    expect(closeSlot).not.toHaveBeenCalled()
    expect(dialog()).toBeNull()
    await runAsHuman('slot.close', { viewId: V1, slotId: S1 })
    expect(closeSlot).toHaveBeenCalledTimes(1)
  })

  it('while [Don\'t save] is out the question stays up and does not say "Saving…"', async () => {
    render(<DraftQuestionHost />)
    const a = await view(P)
    await edit(a.binding)
    const release = shell.holdAnswer('draft_revert')
    const go = beforeClosing(a.element) as Promise<boolean>
    await waitFor(() => expect(dialog()).not.toBeNull())
    fireEvent.click(screen.getByTestId('draft-close-alternative'))
    await advance(SHOW_AFTER_MS)
    expect(isOff('draft-close-alternative')).toBe(true)
    expect(screen.getByTestId('draft-close-confirm').textContent).toBe('Save')
    expect(screen.getByTestId('draft-close-alternative').querySelector('svg')).not.toBeNull()
    release()
    await expect(go).resolves.toBe(true)
  })

  /** The slot `s1` showing the dirty draft p, a close command that waits, and the person's close of it answered [Save]. */
  async function closeWithCommandOut() {
    render(<DraftQuestionHost />)
    let settle: () => void = () => {}
    let refuse: (e: Error) => void = () => {}
    const closeSlot = vi.fn(
      () =>
        new Promise<void>((resolve, reject) => {
          settle = resolve
          refuse = reject
        }),
    )
    useViewStore.setState({ closeSlot })
    const a = await view(P)
    await edit(a.binding)
    slot(a.element, S1)
    const closing = runAsHuman('slot.close', { viewId: V1, slotId: S1 }) as Promise<unknown>
    await waitFor(() => expect(dialog()).not.toBeNull())
    fireEvent.click(screen.getByTestId('draft-close-confirm'))
    await waitFor(() => expect(closeSlot).toHaveBeenCalledTimes(1))
    return { ...a, closeSlot, closing, settle: () => settle(), refuse: (e: Error) => refuse(e) }
  }

  it('the window stays blocked until the close command settles: the question is up, no longer says "Saving…", and another close or leave does nothing', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    const { closeSlot, closing, settle } = await closeWithCommandOut()
    await advance(SHOW_AFTER_MS)
    expect(isOff('draft-close-confirm')).toBe(true)
    expect(screen.getByTestId('draft-close-confirm').textContent).toBe('Save')
    expect(screen.getByTestId('draft-close-cancel').textContent).toBe('Close')
    await runAsHuman('slot.close', { viewId: V1, slotId: S1 })
    await expect(confirmLeave(['nobody'])).resolves.toBe(false)
    expect(closeSlot).toHaveBeenCalledTimes(1)
    settle()
    await closing
    await waitFor(() => expect(dialog()).toBeNull())
    await expect(confirmLeave(['nobody'])).resolves.toBe(true)
  })

  it('a close command that fails is the caller\'s to report; the window is free again', async () => {
    const { closing, refuse } = await closeWithCommandOut()
    refuse(new Error('no such slot'))
    await expect(closing).rejects.toThrow('no such slot')
    await waitFor(() => expect(dialog()).toBeNull())
    await expect(confirmLeave(['nobody'])).resolves.toBe(true)
  })

  it('[Close] frees the window from a close command that never answers', async () => {
    const { closeSlot } = await closeWithCommandOut()
    fireEvent.click(screen.getByTestId('draft-close-cancel'))
    await waitFor(() => expect(dialog()).toBeNull())
    await expect(confirmLeave(['nobody'])).resolves.toBe(true)
    void runAsHuman('slot.close', { viewId: V1, slotId: S1 })
    await waitFor(() => expect(closeSlot).toHaveBeenCalledTimes(2))
  })

  it("[Close] while [Don't save] waits for a write drops the discard: an edit made after it is kept", async () => {
    render(<DraftQuestionHost />)
    const a = await view(P)
    shell.holdWrites = true
    a.binding.edit({ type: 'remove', section: 'skills', index: 0 })
    const go = beforeClosing(a.element) as Promise<boolean>
    await waitFor(() => expect(dialog()).not.toBeNull())
    fireEvent.click(screen.getByTestId('draft-close-alternative'))
    await advance(0)
    fireEvent.click(screen.getByTestId('draft-close-cancel'))
    await expect(go).resolves.toBe(false)
    a.binding.edit({ type: 'remove', section: 'skills', index: 0 })
    shell.releaseWrites()
    await waitFor(() => expect(shell.callsOf('draft_write')).toHaveLength(2))
    await advance(0)
    expect(shell.callsOf('draft_revert')).toEqual([])
    expect(shownLists(a.binding.getState().view)).toEqual(lists([]))
    expect(shell.entry('d', P)!.current).toEqual(entryArgs(lists([])))
  })

  it('[Close] alone drops a discard that still waits for a write, and so does an edit made after a [Revert] in the editor', async () => {
    render(<DraftQuestionHost />)
    const a = await view(P)
    shell.holdWrites = true
    a.binding.edit({ type: 'remove', section: 'skills', index: 0 })
    const go = beforeClosing(a.element) as Promise<boolean>
    await waitFor(() => expect(dialog()).not.toBeNull())
    fireEvent.click(screen.getByTestId('draft-close-alternative'))
    await advance(0)
    fireEvent.click(screen.getByTestId('draft-close-cancel'))
    await go
    shell.releaseWrites()
    await advance(0)
    expect(shell.callsOf('draft_revert')).toEqual([])
    expect(a.binding.dirty).toBe(true)

    shell.holdWrites = true
    a.binding.undo()
    const reverted = a.binding.revert()
    a.binding.redo()
    shell.releaseWrites()
    await expect(reverted).resolves.toBeNull()
    expect(shell.callsOf('draft_revert')).toEqual([])
    expect(shownLists(a.binding.getState().view)).toEqual(lists(['team/b']))
  })

  it('an edit made while a revert is out stays on screen and is written after the revert went through', async () => {
    const a = await view(P)
    await edit(a.binding)
    const release = shell.holdAnswer('draft_revert')
    const reverted = a.binding.revert()
    await waitFor(() => expect(shell.callsOf('draft_revert')).toHaveLength(1))
    a.binding.edit({ type: 'remove', section: 'skills', index: 0 })
    await advance(0)
    expect(shell.callsOf('draft_write')).toHaveLength(1)
    expect(shownLists(a.binding.getState().view)).toEqual(lists([]))
    release()
    await expect(reverted).resolves.toBeNull()
    await waitFor(() => expect(shell.callsOf('draft_write')).toHaveLength(2))
    await advance(0)
    expect(shell.entry('d', P)!.current).toEqual(entryArgs(lists([])))
    expect(shownLists(a.binding.getState().view)).toEqual(lists([]))
    expect(a.binding.dirty).toBe(true)
  })

  it('an edit made while a revert is out is written also when the revert fails', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    const a = await view(P)
    await edit(a.binding)
    let refuse: (e: Error) => void = () => {}
    const revert = vi.spyOn(presetDrafts, 'revert').mockImplementation(() => new Promise((_, reject) => (refuse = reject)))
    try {
      const reverted = a.binding.revert()
      await waitFor(() => expect(revert).toHaveBeenCalledTimes(1))
      a.binding.edit({ type: 'remove', section: 'skills', index: 0 })
      await advance(0)
      expect(shell.callsOf('draft_write')).toHaveLength(1)
      refuse(new Error('no answer'))
      await expect(reverted).resolves.toBe('no answer')
      await waitFor(() => expect(shell.entry('d', P)!.current).toEqual(entryArgs(lists([]))))
      expect(shownLists(a.binding.getState().view)).toEqual(lists([]))
    } finally {
      revert.mockRestore()
    }
  })

  it('an answer that breaks shows as a failure in the same dialog', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {})
    render(<DraftQuestionHost />)
    const a = await view(P)
    await edit(a.binding)
    vi.spyOn(a.binding, 'save').mockRejectedValue(new Error('boom'))
    const go = beforeClosing(a.element) as Promise<boolean>
    await waitFor(() => expect(dialog()).not.toBeNull())
    const shown = dialog()
    fireEvent.click(screen.getByTestId('draft-close-confirm'))
    await waitFor(() => expect(screen.getByRole('alert').textContent).toBe('Last save failed: boom'))
    expect(dialog()).toBe(shown)
    await advance(MODAL_GUARD_MS)
    fireEvent.click(screen.getByTestId('draft-close-cancel'))
    await expect(go).resolves.toBe(false)
  })

  it('the host going away while a question is open gives the close up: the next close asks again', async () => {
    const { unmount } = render(<DraftQuestionHost />)
    const a = await view(P)
    await edit(a.binding)
    const go = beforeClosing(a.element) as Promise<boolean>
    await waitFor(() => expect(dialog()).not.toBeNull())
    unmount()
    await expect(go).resolves.toBe(false)
    await expect(confirmLeave(['nobody'])).resolves.toBe(true)
    render(<DraftQuestionHost />)
    void beforeClosing(a.element)
    await waitFor(() => expect(dialog()).not.toBeNull())
  })
})

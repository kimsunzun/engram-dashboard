// LeavePrompt (ADR-0512) — the in-page leave prompt `confirmLeave` opens, over fake registrations: the prompt and its buttons, Discard,
// Cancel / Esc, a backdrop press doing nothing, [Save] (the patch it read, one panel after another, Cancel between them, the conflict
// check, the turn-on hold, "Saving…" after 1 s), the wait for runs in flight ("Saving changes…"), a leave that stops (the first
// failure, "and N more", its layout tab active, focus on [Cancel]) and a registration that goes or is replaced (closed as Cancel).

import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { SHOW_AFTER_MS, type RunResult } from '../../components/ui/daemonWait'
import { Modal } from '../../components/ui/Modal'
import { MODAL_LIVE } from '../../components/ui/modalStack'
import { setLanguage } from '../../i18n'
import { en } from '../../i18n/en'
import { ko } from '../../i18n/ko'
import { useViewStore, type CachedView } from '../../store/viewStore'
import { askedLeave, confirmLeave, register, type CardPatch, type Registration, type SaveResult } from './leaveCheck'
import LeavePrompt from './LeavePrompt'
import { HOLD_MS } from './pcLink/peerUi'

function deferred<T>() {
  let resolve: (value: T) => void = () => {}
  const promise = new Promise<T>(r => {
    resolve = r
  })
  return { promise, resolve: (value: T) => act(async () => resolve(value)) }
}

/** A panel's registration: pending while `patch` holds a field; every `save` call recorded. */
function panel(o: { patch?: CardPatch; runs?: Promise<RunResult>[]; save?: (patch: CardPatch) => Promise<SaveResult> } = {}) {
  const state = { patch: o.patch ?? {}, runs: o.runs ?? [] }
  const saves: CardPatch[] = []
  const reg: Registration = {
    hasPendingEdits: () => Object.keys(state.patch).length > 0,
    patch: () => state.patch,
    inFlight: () => state.runs,
    save: patch => {
      saves.push(patch)
      return o.save ? o.save(patch) : Promise.resolve({ outcome: 'ok' })
    },
  }
  return { reg, saves, state }
}

const unregisters: Array<() => void> = []
function mount(slotId: string, reg: Registration) {
  unregisters.push(register(slotId, reg))
}

/** Asks a leave of `slots` with the prompt drawn; `result()` = what it resolved with so far (`undefined` while asked). */
async function leave(slots: string[]) {
  let answer: boolean | undefined
  let rejected = false
  await act(async () => {
    confirmLeave(slots).then(
      r => (answer = r),
      () => (rejected = true),
    )
  })
  return { result: () => answer, rejected: () => rejected }
}

const button = (name: 'save' | 'discard' | 'cancel') => screen.getByTestId(`leave-prompt-${name}`)
const isOff = (el: HTMLElement) => el.getAttribute('aria-disabled') === 'true'
const prompt = () => screen.queryByTestId('leave-prompt-overlay')
async function click(el: HTMLElement) {
  fireEvent.click(el)
  await act(async () => {})
}
async function advance(ms: number) {
  await act(async () => {
    vi.advanceTimersByTime(ms)
  })
}

beforeEach(() => {
  vi.useFakeTimers()
  render(<LeavePrompt label="main" />)
})

afterEach(() => {
  act(() => askedLeave()?.settle(false))
  for (const unregister of unregisters.splice(0)) unregister()
  cleanup()
  vi.useRealTimers()
})

describe('LeavePrompt — asking', () => {
  it('a clean or unregistered slot leaves at once with no prompt', async () => {
    mount('clean', panel().reg)
    const asked = await leave(['clean', 'nobody'])
    expect(asked.result()).toBe(true)
    expect(prompt()).toBeNull()
  })

  it('a slot with pending edits asks "Save changes?" with [Save] [Discard] [Cancel], the focus on [Cancel]', async () => {
    mount('s1', panel({ patch: { relay: 'https://r' } }).reg)
    const asked = await leave(['s1'])
    expect(asked.result()).toBeUndefined()
    expect(screen.getByRole('alertdialog').textContent).toContain(en.pcLink.leaveTitle)
    expect(screen.getByRole('alertdialog').textContent).toContain(en.pcLink.leaveBody)
    expect([...prompt()!.querySelectorAll('button')].map(b => b.textContent)).toEqual(['Save', 'Discard', 'Cancel'])
    expect(document.activeElement).toBe(button('cancel'))
  })

  it('[Discard] lets the action run and leaves the drafts to the panel — nothing saved', async () => {
    const a = panel({ patch: { relay: 'https://r' } })
    mount('s1', a.reg)
    const asked = await leave(['s1'])
    await click(button('discard'))
    expect(asked.result()).toBe(true)
    expect(a.saves).toEqual([])
    expect(a.reg.patch()).toEqual({ relay: 'https://r' })
    expect(prompt()).toBeNull()
  })

  it.each([
    ['[Cancel]', () => fireEvent.click(button('cancel'))],
    ['Esc', () => fireEvent.keyDown(screen.getByRole('alertdialog'), { key: 'Escape' })],
  ])('%s runs nothing and resolves false — never a rejection', async (_name, cancel) => {
    const a = panel({ patch: { relay: 'https://r' } })
    mount('s1', a.reg)
    const asked = await leave(['s1'])
    await act(async () => cancel())
    expect(asked.result()).toBe(false)
    expect(asked.rejected()).toBe(false)
    expect(a.saves).toEqual([])
    expect(prompt()).toBeNull()
  })

  it('a backdrop press does nothing — the prompt stays, the leave stays asked and nothing is saved (settings-ui rule 12)', async () => {
    const a = panel({ patch: { relay: 'https://r' } })
    mount('s1', a.reg)
    const asked = await leave(['s1'])
    expect(fireEvent.mouseDown(prompt()!, { button: 0 })).toBe(false)
    await act(async () => {})
    expect(prompt()).not.toBeNull()
    expect(asked.result()).toBeUndefined()
    expect(a.saves).toEqual([])
    expect(document.activeElement).toBe(button('cancel'))
  })

  it('a second leave while one is asked does not run — of a clean slot neither — and the first stays asked', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    mount('s1', panel({ patch: { relay: 'https://r' } }).reg)
    mount('clean', panel().reg)
    const first = await leave(['s1'])
    const second = await leave(['s1'])
    const clean = await leave(['clean'])
    expect(second.result()).toBe(false)
    expect(clean.result()).toBe(false)
    expect(warn).toHaveBeenCalledTimes(2)
    expect(first.result()).toBeUndefined()
    expect(prompt()).not.toBeNull()
  })
})

describe('LeavePrompt — [Save]', () => {
  it('saves the patch it read and runs the action once the save succeeds', async () => {
    const a = panel({ patch: { relay_on: false, relay: 'https://r' } })
    mount('s1', a.reg)
    const asked = await leave(['s1'])
    await click(button('save'))
    expect(a.saves).toEqual([{ relay_on: false, relay: 'https://r' }])
    expect(asked.result()).toBe(true)
  })

  it('[Save] and [Discard] go off at once; [Save] reads "Saving…" after 1 s; [Cancel] stays on', async () => {
    const reply = deferred<SaveResult>()
    mount('s1', panel({ patch: { relay: 'https://r' }, save: () => reply.promise }).reg)
    const asked = await leave(['s1'])
    await click(button('save'))
    expect([isOff(button('save')), isOff(button('discard')), isOff(button('cancel'))]).toEqual([true, true, false])
    expect(button('save').textContent).toBe('Save')
    await advance(SHOW_AFTER_MS)
    expect(button('save').textContent).toBe(en.pcLink.saving)
    await reply.resolve({ outcome: 'ok' })
    expect(asked.result()).toBe(true)
  })

  it('several panels save one after another, with the patches the check read; the action runs after both succeed', async () => {
    const first = deferred<SaveResult>()
    const a = panel({ patch: { relay: 'https://a' }, save: () => first.promise })
    const b = panel({ patch: { port: '47200' } })
    mount('a', a.reg)
    mount('b', b.reg)
    const asked = await leave(['a', 'b'])
    await click(button('save'))
    expect(a.saves).toHaveLength(1)
    expect(b.saves).toHaveLength(0)
    // A field typed after the check is not sent.
    b.state.patch = { port: '47200', lan: true }
    await first.resolve({ outcome: 'ok' })
    expect(b.saves).toEqual([{ port: '47200' }])
    expect(asked.result()).toBe(true)
  })

  it('[Cancel] during the first save sends nothing more and runs nothing — the first ends on its card', async () => {
    const first = deferred<SaveResult>()
    const a = panel({ patch: { relay: 'https://a' }, save: () => first.promise })
    const b = panel({ patch: { port: '47200' } })
    mount('a', a.reg)
    mount('b', b.reg)
    const asked = await leave(['a', 'b'])
    await click(button('save'))
    await click(button('cancel'))
    expect(asked.result()).toBe(false)
    await first.resolve({ outcome: 'ok' })
    expect(b.saves).toEqual([])
  })

  it('two panels with different values for one field: nothing sent, the line names the first field in card order, [Save] off, focus on [Cancel]', async () => {
    const a = panel({ patch: { relay: 'https://a', port: '1' } })
    const b = panel({ patch: { lan: true, relay: 'https://b', port: '2' } })
    mount('a', a.reg)
    mount('b', b.reg)
    const asked = await leave(['a', 'b'])
    // `lan: true` turns a method on — past the hold. The press keeps the focus on [Save], so the move to [Cancel] is the prompt's.
    await advance(HOLD_MS)
    button('save').focus()
    await click(button('save'))
    expect(a.saves).toEqual([])
    expect(b.saves).toEqual([])
    expect(screen.getByTestId('leave-prompt-conflict').textContent).toBe(
      en.pcLink.leaveConflict.replace('{field}', `${en.pcLink.methodRelay} ${en.pcLink.andMore.replace('{count}', '1')}`),
    )
    // The conflict took the question's place: [Discard] is held too, so the second click of a double click does not reach it.
    expect([isOff(button('save')), isOff(button('discard')), isOff(button('cancel'))]).toEqual([true, true, false])
    expect(document.activeElement).toBe(button('cancel'))
    await click(button('discard'))
    expect(asked.result()).toBeUndefined()
    await advance(HOLD_MS)
    expect([isOff(button('save')), isOff(button('discard')), isOff(button('cancel'))]).toEqual([true, false, false])
  })

  it('a prompt right after another dialog of the window holds [Save] and [Discard]; [Cancel] answers', async () => {
    const a = panel({ patch: { relay: 'x' } })
    mount('s1', a.reg)
    await leave(['s1'])
    await click(button('cancel'))
    const asked = await leave(['s1'])
    expect([isOff(button('save')), isOff(button('discard')), isOff(button('cancel'))]).toEqual([true, true, false])
    await click(button('save'))
    await click(button('discard'))
    expect(a.saves).toEqual([])
    expect(asked.result()).toBeUndefined()
    await advance(HOLD_MS)
    await click(button('discard'))
    expect(asked.result()).toBe(true)
  })

  it('the same value for one field in two panels is no conflict', async () => {
    const a = panel({ patch: { relay: 'https://same' } })
    const b = panel({ patch: { relay: 'https://same', lan: true } })
    mount('a', a.reg)
    mount('b', b.reg)
    const asked = await leave(['a', 'b'])
    await advance(HOLD_MS)
    await click(button('save'))
    expect(screen.queryByTestId('leave-prompt-conflict')).toBeNull()
    expect([a.saves, b.saves]).toEqual([[{ relay: 'https://same' }], [{ relay: 'https://same', lan: true }]])
    expect(asked.result()).toBe(true)
  })

  it('a patch that turns a method on holds the press for HOLD_MS; a turn-off is never held', async () => {
    const on = panel({ patch: { lan: true } })
    mount('on', on.reg)
    const asked = await leave(['on'])
    expect(isOff(button('save'))).toBe(true)
    await click(button('save'))
    expect(on.saves).toEqual([])
    await advance(HOLD_MS)
    await click(button('save'))
    expect(on.saves).toEqual([{ lan: true }])
    expect(asked.result()).toBe(true)

    const off = panel({ patch: { lan: false } })
    mount('off', off.reg)
    // Past the hold of a prompt that follows the one before.
    await advance(HOLD_MS)
    await leave(['off'])
    await click(button('save'))
    expect(off.saves).toEqual([{ lan: false }])
  })

  it.each([
    [
      'refused',
      { outcome: 'failed', refusal: { code: 'INVALID_ARGUMENT', detail: 'relay: not a URL', tag: 'methods' } } as SaveResult,
      `${en.pcLink.refusedSetting} ${en.pcLink.refusalCheckValue} relay: not a URL`,
    ],
    ['not answered', { outcome: 'noAnswer', label: 'pcLink.noAnswerMethods' } as SaveResult, en.pcLink.noAnswerMethods],
  ])('a save %s stops the leave: the prompt stays with its text and only [Cancel], focus on [Cancel], later saves not sent', async (_n, result, text) => {
    const a = panel({ patch: { relay: 'x' }, save: async () => result })
    const b = panel({ patch: { port: '47200' } })
    mount('a', a.reg)
    mount('b', b.reg)
    const asked = await leave(['a', 'b'])
    button('save').focus()
    await click(button('save'))
    expect(screen.getByTestId('leave-prompt-error').textContent).toBe(text)
    expect([isOff(button('save')), isOff(button('discard')), isOff(button('cancel'))]).toEqual([true, true, false])
    expect(document.activeElement).toBe(button('cancel'))
    expect(b.saves).toEqual([])
    expect(asked.result()).toBeUndefined()
    await click(button('cancel'))
    expect(asked.result()).toBe(false)
  })

  it("a registration replaced before its turn closes the prompt as Cancel — its save is not sent", async () => {
    const first = deferred<SaveResult>()
    const a = panel({ patch: { relay: 'https://a' }, save: () => first.promise })
    const b = panel({ patch: { port: '47200' } })
    mount('a', a.reg)
    mount('b', b.reg)
    const asked = await leave(['a', 'b'])
    await click(button('save'))
    await act(async () => mount('b', panel({ patch: { port: '47200' } }).reg))
    expect(asked.result()).toBe(false)
    expect(prompt()).toBeNull()
    await first.resolve({ outcome: 'ok' })
    expect(b.saves).toEqual([])
  })

  it('a registration removed while the prompt asks closes it as Cancel', async () => {
    const a = panel({ patch: { relay: 'https://a' } })
    const unregister = register('a', a.reg)
    const asked = await leave(['a'])
    await act(async () => unregister())
    expect(asked.result()).toBe(false)
    expect(prompt()).toBeNull()
    expect(a.saves).toEqual([])
  })
})

describe('LeavePrompt — the focus', () => {
  it('goes back on close to what held it when the leave was asked', async () => {
    const opener = document.createElement('button')
    document.body.append(opener)
    try {
      opener.focus()
      mount('s1', panel({ patch: { relay: 'https://r' } }).reg)
      await leave(['s1'])
      expect(document.activeElement).toBe(button('cancel'))
      await act(async () => fireEvent.keyDown(screen.getByRole('alertdialog'), { key: 'Escape' }))
      expect(prompt()).toBeNull()
      expect(document.activeElement).toBe(opener)
    } finally {
      opener.remove()
    }
  })

  // ADR-0540: a title-row button is not inert under a modal, so it could take the focus out of the modal still open.
  it('closing beneath another modal does not give the focus to a title-row button that had it', async () => {
    render(<button type="button" data-testid="caption" {...MODAL_LIVE} />)
    screen.getByTestId('caption').focus()
    mount('s1', panel({ patch: { relay: 'https://r' } }).reg)
    await leave(['s1'])
    render(
      <Modal testId="above" labelledBy="above-title">
        <p id="above-title">above</p>
      </Modal>,
    )
    const above = document.activeElement
    expect(screen.getByTestId('above').contains(above)).toBe(true)
    await act(async () => askedLeave()?.settle(false))
    expect(prompt()).toBeNull()
    expect(document.activeElement).toBe(above)
  })

  it('stays put when that element left the page meanwhile', async () => {
    const opener = document.createElement('button')
    document.body.append(opener)
    opener.focus()
    mount('s1', panel({ patch: { relay: 'https://r' } }).reg)
    await leave(['s1'])
    opener.remove()
    await click(button('discard'))
    expect(document.activeElement).not.toBe(opener)
  })
})

describe('LeavePrompt — a registration that goes', () => {
  it('removed between confirmLeave and the prompt mounting: the prompt closes as Cancel', async () => {
    const unregister = register('s1', panel({ patch: { relay: 'https://r' } }).reg)
    let answer: boolean | undefined
    await act(async () => {
      void confirmLeave(['s1']).then(r => (answer = r))
      unregister()
    })
    expect(answer).toBe(false)
    expect(prompt()).toBeNull()
  })

  it.each([
    ['removed', (unregister: () => void) => unregister()],
    ['replaced', () => mount('s1', panel().reg)],
  ])('%s during "Saving changes…": the prompt closes as Cancel, the action does not run', async (_n, change) => {
    const run = deferred<RunResult>()
    const unregister = register('s1', panel({ runs: [run.promise] }).reg)
    const asked = await leave(['s1'])
    expect(screen.getByTestId('leave-prompt-waiting')).toBeTruthy()
    await act(async () => change(unregister))
    expect(asked.result()).toBe(false)
    expect(prompt()).toBeNull()
    await run.resolve({ outcome: 'ok' })
    expect(asked.result()).toBe(false)
    unregister()
  })
})

describe('LeavePrompt — a leave waits for sends in flight', () => {
  it('"Saving changes…" with only [Cancel] on; all succeed with nothing pending → the action runs', async () => {
    const run = deferred<RunResult>()
    mount('s1', panel({ runs: [run.promise] }).reg)
    const asked = await leave(['s1'])
    expect(screen.getByTestId('leave-prompt-waiting').textContent).toBe(en.pcLink.savingChanges)
    expect([isOff(button('save')), isOff(button('discard')), isOff(button('cancel'))]).toEqual([true, true, false])
    await run.resolve({ outcome: 'ok' })
    expect(asked.result()).toBe(true)
  })

  it('all succeed with edits still pending → the prompt asks', async () => {
    const run = deferred<RunResult>()
    mount('s1', panel({ patch: { port: '1' }, runs: [run.promise] }).reg)
    const asked = await leave(['s1'])
    await run.resolve({ outcome: 'ok' })
    expect(asked.result()).toBeUndefined()
    expect(screen.queryByTestId('leave-prompt-waiting')).toBeNull()
    expect(isOff(button('save'))).toBe(false)
  })

  it('[Cancel] while waiting runs nothing', async () => {
    const run = deferred<RunResult>()
    mount('s1', panel({ runs: [run.promise] }).reg)
    const asked = await leave(['s1'])
    await click(button('cancel'))
    expect(asked.result()).toBe(false)
    await run.resolve({ outcome: 'ok' })
    expect(asked.result()).toBe(false)
  })

  it('stops only after every run settled: the first failure in registration order (label before message) and "and 1 more", its tab active', async () => {
    const switchTab = vi.fn(async () => undefined)
    const cached = (id: string) => ({ layout: { type: 'slot', id, content: { type: 'empty' } } }) as unknown as CachedView
    useViewStore.setState({
      windows: { main: { windowId: 'main', number: 1, tabs: [{ id: 'v1', name: 'A', named: true }, { id: 'v2', name: 'B', named: true }], active: 'v1', version: 1 } },
      layouts: { v1: cached('b'), v2: cached('a') },
      switchTab,
    })
    const runA = deferred<RunResult>()
    const runB = deferred<RunResult>()
    mount('a', panel({ runs: [runA.promise] }).reg)
    mount('b', panel({ runs: [runB.promise] }).reg)
    const asked = await leave(['b', 'a'])
    // Away from [Cancel], where the prompt opened it, so the stop's move is seen.
    act(() => button('save').focus())
    expect(document.activeElement).toBe(button('save'))
    await runB.resolve({ outcome: 'failed', refusal: { detail: 'b refused' } })
    expect(screen.getByTestId('leave-prompt-waiting')).toBeTruthy()
    await runA.resolve({ outcome: 'noAnswer', label: 'pcLink.noAnswerName' })
    const error = screen.getByTestId('leave-prompt-error')
    expect([...error.querySelectorAll('p')].map(p => p.textContent)).toEqual([en.pcLink.noAnswerName, en.pcLink.andMore.replace('{count}', '1')])
    expect(switchTab).toHaveBeenCalledWith('main', 'v2')
    expect(document.activeElement).toBe(button('cancel'))
    expect(asked.result()).toBeUndefined()
  })

  it('within one panel the first failure is the one admitted first', async () => {
    const early = deferred<RunResult>()
    const late = deferred<RunResult>()
    mount('s1', panel({ runs: [early.promise, late.promise] }).reg)
    await leave(['s1'])
    await late.resolve({ outcome: 'failed', refusal: { detail: 'late' } })
    await early.resolve({ outcome: 'failed', refusal: { detail: 'early' } })
    expect(screen.getByTestId('leave-prompt-error').querySelector('p')!.textContent).toBe(`${en.pcLink.refusedOther} early`)
  })

  it('a stopped prompt stays when its panel goes — its text may be the only place the outcome shows', async () => {
    const run = deferred<RunResult>()
    const unregister = register('s1', panel({ runs: [run.promise] }).reg)
    const asked = await leave(['s1'])
    await run.resolve({ outcome: 'failed', refusal: { detail: 'refused' } })
    await act(async () => unregister())
    expect(screen.getByTestId('leave-prompt-error').textContent).toBe(`${en.pcLink.refusedOther} refused`)
    expect(asked.result()).toBeUndefined()
  })

  // ADR-0519 · ADR-0373: the stopped prompt keeps the outcome as data, so a language switch re-words it.
  it.each([
    [
      'a refusal',
      { outcome: 'failed', refusal: { code: 'INTERNAL', detail: 'disk full', tag: 'remove' } } as RunResult,
      `${en.pcLink.refusedRemove} ${en.pcLink.refusalTryAgain} disk full`,
      `${ko.pcLink.refusedRemove} ${ko.pcLink.refusalTryAgain} disk full`,
    ],
    ['a caller line', { outcome: 'noAnswer', label: 'pcLink.noAnswerChange' } as RunResult, en.pcLink.noAnswerChange, ko.pcLink.noAnswerChange],
  ])('a language switch re-words a stopped prompt showing %s', async (_name, result, english, korean) => {
    const run = deferred<RunResult>()
    mount('s1', panel({ runs: [run.promise] }).reg)
    await leave(['s1'])
    await run.resolve(result)
    const line = () => screen.getByTestId('leave-prompt-error').querySelector('p')!.textContent
    expect(line()).toBe(english)
    try {
      act(() => {
        setLanguage('ko')
      })
      expect(line()).toBe(korean)
    } finally {
      act(() => {
        setLanguage('en')
      })
    }
    expect(line()).toBe(english)
  })

  it.each([
    ['an approval used up wins over the not-found line', { reason: 'applied_failed' }, `${en.pcLink.refusedAppliedFailed} applying failed`],
    ['any other not-found refusal shows the not-found line', undefined, en.pcLink.noLongerWaiting],
  ])('a stopped answer run: %s', async (_name, args, text) => {
    const run = deferred<RunResult>()
    mount('s1', panel({ runs: [run.promise] }).reg)
    await leave(['s1'])
    await run.resolve({
      outcome: 'failed',
      refusal: { code: 'NOT_FOUND', ...(args ? { args } : {}), detail: 'applying failed', tag: 'answer' },
      label: 'pcLink.noLongerWaiting',
    })
    expect(screen.getByTestId('leave-prompt-error').querySelector('p')!.textContent).toBe(text)
  })
})

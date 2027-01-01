// LeavePrompt (ADR-0512 · ADR-0548 decision 4) — the in-page leave prompt `confirmLeave` opens, over fake registrations: Chrome's question and its
// two answers, Cancel / Esc, a backdrop press doing nothing, the wait for runs in flight ("Saving changes…"), what it asks over — a run that
// did not land (the first failure, "and N more", its layout tab active) or a typed value left over — the hold of the question that takes the
// wait's place, and a registration that goes or is replaced.

import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

// The real client looks for the shell at import and warns on the real clock while it retries: a line too many in the counted ones below.
vi.mock('../../api/clientFactory', () => ({ agentClient: {} }))

import { BusCommandError, CommandDeadlineError } from '../../api/agentClient'
import { useDaemonWait, type DaemonWait, type DaemonWaitOptions, type WaitOutcome } from '../../components/ui/daemonWait'
import { Modal } from '../../components/ui/Modal'
import { MODAL_LIVE } from '../../components/ui/modalStack'
import { forgetNotices, raised } from '../../components/ui/testing/notices'
import { answerBack } from '../../device/backLayers'
import { setLanguage } from '../../i18n'
import { en } from '../../i18n/en'
import { ko } from '../../i18n/ko'
import { useViewStore, type CachedView } from '../../store/viewStore'
import { askedLeave, confirmLeave, register, type Registration } from './leaveCheck'
import LeavePrompt from './LeavePrompt'
import { HOLD_MS } from './pcLink/peerUi'
import { SettingsPanelHost } from './SettingsPanelHost'

function deferred<T>() {
  let resolve: (value: T) => void = () => {}
  const promise = new Promise<T>(r => {
    resolve = r
  })
  return { promise, resolve: (value: T) => act(async () => resolve(value)) }
}

/** A panel's registration: `pending` = it holds a typed value the daemon does not have. */
function panel(o: { pending?: boolean; runs?: Promise<WaitOutcome>[] } = {}) {
  const state = { pending: o.pending ?? false }
  const reg: Registration = {
    commit: () => {},
    hasPendingEdits: () => state.pending,
    inFlight: () => o.runs ?? [],
  }
  return { reg, state }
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

const button = (name: 'leave' | 'cancel') => screen.getByTestId(`leave-prompt-${name}`)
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
  forgetNotices()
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

  it('a slot with a typed value left over asks in Chrome\'s words with [Cancel] [Leave], the focus on [Cancel]', async () => {
    mount('s1', panel({ pending: true }).reg)
    const asked = await leave(['s1'])
    expect(asked.result()).toBeUndefined()
    const dialog = screen.getByRole('alertdialog', { name: en.pcLink.leaveTitle })
    expect(dialog.textContent).toContain(en.pcLink.leaveBody)
    expect([...dialog.querySelectorAll('button')].map(b => b.textContent)).toEqual([en.peers.cancel, en.pcLink.leave])
    expect(screen.queryByTestId('leave-prompt-error')).toBeNull()
    expect(document.activeElement).toBe(button('cancel'))
  })

  it('[Leave] lets the action run', async () => {
    mount('s1', panel({ pending: true }).reg)
    const asked = await leave(['s1'])
    await click(button('leave'))
    expect(asked.result()).toBe(true)
    expect(prompt()).toBeNull()
  })

  it.each([
    ['[Cancel]', () => fireEvent.click(button('cancel'))],
    ['Esc', () => fireEvent.keyDown(screen.getByRole('alertdialog'), { key: 'Escape' })],
  ])('%s runs nothing and resolves false — never a rejection', async (_name, cancel) => {
    mount('s1', panel({ pending: true }).reg)
    const asked = await leave(['s1'])
    await act(async () => cancel())
    expect(asked.result()).toBe(false)
    expect(asked.rejected()).toBe(false)
    expect(prompt()).toBeNull()
  })

  it('a backdrop press does nothing — the prompt stays and the leave stays asked (settings-ui rule 12)', async () => {
    mount('s1', panel({ pending: true }).reg)
    const asked = await leave(['s1'])
    expect(fireEvent.mouseDown(prompt()!, { button: 0 })).toBe(false)
    await act(async () => {})
    expect(prompt()).not.toBeNull()
    expect(asked.result()).toBeUndefined()
    expect(document.activeElement).toBe(button('cancel'))
  })

  it('a second leave while one is asked does not run — of a clean slot neither — and the first stays asked', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    mount('s1', panel({ pending: true }).reg)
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

describe('LeavePrompt — which presses count (ADR-0547)', () => {
  it('a prompt right after another dialog of the window is held — every button and Esc', async () => {
    mount('s1', panel({ pending: true }).reg)
    await leave(['s1'])
    await click(button('cancel'))
    const asked = await leave(['s1'])
    expect([isOff(button('leave')), isOff(button('cancel'))]).toEqual([true, true])
    for (const name of ['leave', 'cancel'] as const) await click(button(name))
    fireEvent.keyDown(button('cancel'), { key: 'Escape' })
    expect(asked.result()).toBeUndefined()
    await advance(HOLD_MS)
    await click(button('leave'))
    expect(asked.result()).toBe(true)
  })

  it('the first press leaves, also right after the window was resized and got the focus', async () => {
    mount('s1', panel({ pending: true }).reg)
    const asked = await leave(['s1'])
    act(() => {
      window.dispatchEvent(new Event('resize'))
      window.dispatchEvent(new Event('focus'))
    })
    await click(button('leave'))
    expect(asked.result()).toBe(true)
  })
})

describe('LeavePrompt — the focus', () => {
  it('goes back on close to what held it when the leave was asked', async () => {
    const opener = document.createElement('button')
    document.body.append(opener)
    try {
      opener.focus()
      mount('s1', panel({ pending: true }).reg)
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
    mount('s1', panel({ pending: true }).reg)
    await leave(['s1'])
    render(
      <Modal onBack="must-answer" testId="above" labelledBy="above-title">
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
    mount('s1', panel({ pending: true }).reg)
    await leave(['s1'])
    opener.remove()
    await click(button('leave'))
    expect(document.activeElement).not.toBe(opener)
  })
})

describe('LeavePrompt — a registration that goes', () => {
  it('removed while the prompt asks over a typed value: the prompt closes as Cancel', async () => {
    const unregister = register('a', panel({ pending: true }).reg)
    const asked = await leave(['a'])
    await act(async () => unregister())
    expect(asked.result()).toBe(false)
    expect(prompt()).toBeNull()
  })

  it('removed between confirmLeave and the prompt mounting: the prompt closes as Cancel', async () => {
    const unregister = register('s1', panel({ pending: true }).reg)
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
    const run = deferred<WaitOutcome>()
    const unregister = register('s1', panel({ runs: [run.promise] }).reg)
    const asked = await leave(['s1'])
    expect(screen.getByTestId('leave-prompt-waiting')).toBeTruthy()
    await act(async () => change(unregister))
    expect(asked.result()).toBe(false)
    expect(prompt()).toBeNull()
    await run.resolve('ok')
    expect(asked.result()).toBe(false)
    unregister()
  })
})

describe('LeavePrompt — a leave waits for sends in flight', () => {
  it('"Saving changes…" with only [Cancel]; all land and nothing is left over → the action runs', async () => {
    const run = deferred<WaitOutcome>()
    mount('s1', panel({ runs: [run.promise] }).reg)
    const asked = await leave(['s1'])
    expect(screen.getByTestId('leave-prompt-waiting').textContent).toBe(en.pcLink.savingChanges)
    expect([...prompt()!.querySelectorAll('button')]).toEqual([button('cancel')])
    await run.resolve('ok')
    expect(asked.result()).toBe(true)
  })

  it('all land with a typed value left over → the prompt asks, in place of the wait and so held for its first second', async () => {
    const run = deferred<WaitOutcome>()
    mount('s1', panel({ pending: true, runs: [run.promise] }).reg)
    const asked = await leave(['s1'])
    await run.resolve('ok')
    expect(asked.result()).toBeUndefined()
    expect(screen.queryByTestId('leave-prompt-waiting')).toBeNull()
    expect(isOff(button('leave'))).toBe(true)
    await advance(HOLD_MS)
    expect(isOff(button('leave'))).toBe(false)
  })

  it.each<[string, WaitOutcome, string]>([
    ['refused', 'failed', en.ui.commandFailed],
    ['not answered', 'noAnswer', en.ui.commandNoAnswer],
  ])('a send %s asks with its text; [Cancel] keeps the view open, [Leave] lets the action run — also while the daemon is down', async (_n, result, text) => {
    for (const [name, answer] of [['cancel', false], ['leave', true]] as const) {
      const run = deferred<WaitOutcome>()
      const unregister = register('s1', panel({ pending: true, runs: [run.promise] }).reg)
      const asked = await leave(['s1'])
      await run.resolve(result)
      expect(screen.getByTestId('leave-prompt-error').textContent).toBe(text)
      expect(document.activeElement).toBe(button('cancel'))
      expect(asked.result()).toBeUndefined()
      await advance(HOLD_MS)
      await click(button(name))
      expect(asked.result()).toBe(answer)
      unregister()
      await advance(HOLD_MS)
    }
  })

  it('[Cancel] while waiting runs nothing', async () => {
    const run = deferred<WaitOutcome>()
    mount('s1', panel({ runs: [run.promise] }).reg)
    const asked = await leave(['s1'])
    await click(button('cancel'))
    expect(asked.result()).toBe(false)
    await run.resolve('ok')
    expect(asked.result()).toBe(false)
  })

  it('asks only after every run settled: the first failure in registration order and "and 1 more", its tab active with every slot shown', async () => {
    const switchTab = vi.fn(async () => undefined)
    const collapseSlot = vi.fn(async () => undefined)
    const cached = (id: string) => ({ layout: { type: 'slot', id, content: { type: 'empty' } } }) as unknown as CachedView
    useViewStore.setState({
      windows: { main: { windowId: 'main', number: 1, tabs: [{ id: 'v1', name: 'A', named: true, expanded: false }, { id: 'v2', name: 'B', named: true, expanded: false }], active: 'v1', version: 1 } },
      layouts: { v1: cached('b'), v2: cached('a') },
      switchTab,
      collapseSlot,
    })
    const runA = deferred<WaitOutcome>()
    const runB = deferred<WaitOutcome>()
    mount('a', panel({ runs: [runA.promise] }).reg)
    mount('b', panel({ runs: [runB.promise] }).reg)
    const asked = await leave(['b', 'a'])
    await runB.resolve('failed')
    expect(screen.getByTestId('leave-prompt-waiting')).toBeTruthy()
    await runA.resolve('noAnswer')
    const error = screen.getByTestId('leave-prompt-error')
    expect([...error.querySelectorAll('p')].map(p => p.textContent)).toEqual([en.ui.commandNoAnswer, en.pcLink.andMore.replace('{count}', '1')])
    expect(switchTab).toHaveBeenCalledWith('main', 'v2')
    // ADR-0574: another slot may fill that tab before this window knows it.
    expect(collapseSlot).toHaveBeenCalledExactlyOnceWith('v2')
    expect(document.activeElement).toBe(button('cancel'))
    expect(asked.result()).toBeUndefined()
  })

  it('within one panel the first failure is the one admitted first', async () => {
    const early = deferred<WaitOutcome>()
    const late = deferred<WaitOutcome>()
    mount('s1', panel({ runs: [early.promise, late.promise] }).reg)
    await leave(['s1'])
    await late.resolve('failed')
    await early.resolve('noAnswer')
    expect(screen.getByTestId('leave-prompt-error').querySelector('p')!.textContent).toBe(en.ui.commandNoAnswer)
  })

  it('a prompt showing a failure stays when its panel goes — its text may be the only place the outcome shows — and can no longer leave', async () => {
    const run = deferred<WaitOutcome>()
    const unregister = register('s1', panel({ runs: [run.promise] }).reg)
    const asked = await leave(['s1'])
    await run.resolve('failed')
    await act(async () => unregister())
    expect(screen.getByTestId('leave-prompt-error').textContent).toBe(en.ui.commandFailed)
    await advance(HOLD_MS)
    await click(button('leave'))
    expect(asked.result()).toBeUndefined()
    await click(button('cancel'))
    expect(asked.result()).toBe(false)
  })

  // ADR-0373: the prompt keeps the outcome as data, so a language switch re-words it.
  it.each<[string, WaitOutcome, string, string]>([
    ['a refusal', 'failed', en.ui.commandFailed, ko.ui.commandFailed],
    ['no answer', 'noAnswer', en.ui.commandNoAnswer, ko.ui.commandNoAnswer],
  ])('a language switch re-words a prompt showing %s', async (_name, result, english, korean) => {
    const run = deferred<WaitOutcome>()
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
})

// ADR-0607 decision 5: over the real panel and the real waiting piece, which leaves to the leave what it waits for.
describe('LeavePrompt — closed during the wait', () => {
  const refusal = () => new BusCommandError({ code: 'INTERNAL', message: 'x' })
  /** A panel `s1` with two controls that each have a send out, and a leave of it asked. */
  async function waitingFor(options: DaemonWaitOptions = {}) {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    const waits: DaemonWait[] = []
    const fail: ((e: unknown) => void)[] = []
    function Control({ at }: { at: number }) {
      waits[at] = useDaemonWait(options)
      return null
    }
    const view = render(
      <SettingsPanelHost slotId="s1">
        <Control at={0} />
        <Control at={1} />
      </SettingsPanelHost>,
    )
    act(() => {
      for (const at of [0, 1]) void waits[at].run(() => new Promise((_resolve, reject) => (fail[at] = reject)))
    })
    const asked = await leave(['s1'])
    return { asked, view, fail: (at: number, e: unknown) => act(async () => fail[at](e)) }
  }
  afterEach(() => {
    vi.restoreAllMocks()
  })

  it.each<[string, (view: { unmount(): void }) => void]>([
    ['[Cancel]', () => void fireEvent.click(button('cancel'))],
    ['Esc', () => void fireEvent.keyDown(screen.getByRole('alertdialog'), { key: 'Escape' })],
    ['Back', () => void answerBack()],
    ['its panel going', view => view.unmount()],
    ['its panel being replaced', () => mount('s1', panel().reg)],
  ])('by %s: a failure that had come is said in the popup, and so is one that comes after it', async (_name, end) => {
    const { asked, view, fail } = await waitingFor()
    await fail(0, refusal())
    expect(screen.getByTestId('leave-prompt-waiting')).toBeTruthy()
    expect(raised()).toEqual([])
    await act(async () => end(view))
    expect([asked.result(), prompt()]).toEqual([false, null])
    expect(raised()).toEqual([en.ui.commandFailed])
    await fail(1, new CommandDeadlineError('peer.add', 10_000))
    expect(raised()).toEqual([en.ui.commandFailed, en.ui.commandNoAnswer])
  })

  it('in the moment before the question is drawn: nothing was shown, so the popup says it', async () => {
    const { asked, fail } = await waitingFor()
    await fail(0, refusal())
    // React draws at the end of `act`: the question is decided by then, and not on the screen.
    await act(async () => {
      void fail(1, refusal())
      for (let i = 0; i < 50; i++) await Promise.resolve()
      askedLeave()!.settle(false)
    })
    expect([asked.result(), prompt()]).toEqual([false, null])
    expect(raised()).toEqual([en.ui.commandFailed])
  })

  it('what was said at its control is not said again', async () => {
    const { fail } = await waitingFor({ saidBy: 'here' })
    await fail(0, refusal())
    await click(button('cancel'))
    expect(raised()).toEqual([])
  })

  it('what the question showed is not said again', async () => {
    const { fail } = await waitingFor()
    await fail(0, refusal())
    await fail(1, refusal())
    expect(screen.getByTestId('leave-prompt-error')).toBeTruthy()
    await advance(HOLD_MS)
    await click(button('cancel'))
    expect(raised()).toEqual([])
  })
})

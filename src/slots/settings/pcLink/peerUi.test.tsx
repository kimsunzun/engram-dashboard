// peerUi — the PC link's safety pieces measured on their own, apart from the screens that use them (the PC connection tab and its
// dialogs): the hold (`useHold`), what counts as a move (`useGeometry` and the move stamp), the guarded and the fixed-width
// button (`Btn`) and the two-step button (`ConfirmBtn`), and which notice a new ID gets — by the operation the daemon's answer names
// (`id_change`), not by the button pressed or the state (`noticeOf`, `NoticeLine`); and a refusal's line by its tagged operation, code
// and reason (`peerCall`, `refusalLine` — ADR-0519).

import { StrictMode, useRef } from 'react'
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { BusCommandError } from '../../../api/agentClient'
import { t } from '../../../i18n'
import { en } from '../../../i18n/en'
import {
  Btn,
  CONFIRM_MS,
  ConfirmBtn,
  HOLD_MS,
  MoveClockContext,
  NoticeLine,
  groupId,
  noticeOf,
  peerCall,
  refusalLine,
  useGeometry,
  useHold,
  type MoveClock,
  type PeerOp,
} from './peerUi'

/** A fake ResizeObserver; `observers` = every observer made, each with the boxes it watches and whether it was disconnected. */
function fakeResizeObserver() {
  const observers: { cb: ResizeObserverCallback; targets: Element[]; disconnected: boolean }[] = []
  vi.stubGlobal(
    'ResizeObserver',
    class {
      private entry: { cb: ResizeObserverCallback; targets: Element[]; disconnected: boolean }
      constructor(cb: ResizeObserverCallback) {
        this.entry = { cb, targets: [], disconnected: false }
        observers.push(this.entry)
      }
      observe(target: Element) {
        this.entry.targets.push(target)
      }
      disconnect() {
        this.entry.disconnected = true
      }
      unobserve() {}
    },
  )
  /** Reports `box` at `width` to every live observer watching it — outside `act`, as the browser does. */
  const resize = (box: Element, width: number) => {
    for (const o of observers.filter(o => !o.disconnected && o.targets.includes(box))) {
      o.cb([{ target: box, contentRect: { width, height: 40 } } as unknown as ResizeObserverEntry], {} as ResizeObserver)
    }
  }
  return { observers, resize }
}

/** A scroll viewport whose content holds the root, and one marked box (a card) inside the root. */
function GeometryProbe({ clock, seen }: { clock: MoveClock; seen: number[] }) {
  const root = useRef<HTMLDivElement>(null)
  const viewport = useRef<HTMLDivElement>(null)
  seen.push(useGeometry(root, viewport, clock))
  return (
    <div ref={viewport} data-testid="viewport">
      <div data-testid="content">
        <div ref={root}>
          <div data-peers-geom="" data-testid="card" />
        </div>
      </div>
    </div>
  )
}

const recent = (clock: MoveClock) => performance.now() - clock.last < HOLD_MS

beforeEach(() => {
  vi.useFakeTimers()
})
afterEach(() => {
  cleanup()
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

describe('useHold', () => {
  it('is held in the very render whose key changed — not one commit later', async () => {
    const log: [string, boolean][] = []
    function Probe({ k }: { k: string }) {
      log.push([k, useHold(k)])
      return null
    }
    const { rerender } = render(<Probe k="a" />)
    await act(async () => {
      vi.advanceTimersByTime(HOLD_MS)
    })
    expect(log[log.length - 1]).toEqual(['a', false])
    rerender(<Probe k="b" />)
    // Every render of the new key until its own timer settles it is held — including the first.
    const renders = log.filter(([k]) => k === 'b')
    expect(renders[0]).toEqual(['b', true])
    // A timer started for an older key does not settle the new one.
    await act(async () => {
      vi.advanceTimersByTime(HOLD_MS / 2)
    })
    expect(log[log.length - 1]).toEqual(['b', true])
    await act(async () => {
      vi.advanceTimersByTime(HOLD_MS / 2)
    })
    expect(log[log.length - 1]).toEqual(['b', false])
  })

  it('a return to an already settled key (A → B → A) is held again — the hold counts changes, not values', async () => {
    const log: [string, boolean][] = []
    function Probe({ k }: { k: string }) {
      log.push([k, useHold(k)])
      return null
    }
    const { rerender } = render(<Probe k="a" />)
    await act(async () => {
      vi.advanceTimersByTime(HOLD_MS)
    })
    expect(log[log.length - 1]).toEqual(['a', false])
    rerender(<Probe k="b" />)
    await act(async () => {
      vi.advanceTimersByTime(HOLD_MS / 2)
    })
    rerender(<Probe k="a" />)
    expect(log[log.length - 1]).toEqual(['a', true])
    // B's timer would have settled by now; A's own revision is not settled until HOLD_MS after the return.
    await act(async () => {
      vi.advanceTimersByTime(HOLD_MS / 2)
    })
    expect(log[log.length - 1]).toEqual(['a', true])
    await act(async () => {
      vi.advanceTimersByTime(HOLD_MS / 2)
    })
    expect(log[log.length - 1]).toEqual(['a', false])
  })

  it('a key change stamps the move clock in that render — before any effect runs', async () => {
    const clock: MoveClock = { last: -Infinity }
    const log: [string, boolean][] = []
    function Probe({ k }: { k: string }) {
      useHold(k, clock)
      // Read during render, after the hook: an effect (or a timer) that stamped the clock would not have run yet.
      log.push([k, recent(clock)])
      return null
    }
    const { rerender } = render(<Probe k="a" />)
    await act(async () => {
      vi.advanceTimersByTime(HOLD_MS)
    })
    expect(recent(clock)).toBe(false)
    rerender(<Probe k="b" />)
    expect(log.find(([k]) => k === 'b')).toEqual(['b', true])
  })
})

describe('useGeometry — what counts as a move', () => {
  it.each([
    ['the viewport scrolls', () => screen.getByTestId('viewport').dispatchEvent(new Event('scroll'))],
    ['the window is resized', () => window.dispatchEvent(new Event('resize'))],
    ['the window comes to the front', () => window.dispatchEvent(new Event('focus'))],
    ['the window becomes visible', () => document.dispatchEvent(new Event('visibilitychange'))],
  ])('%s: the clock is stamped at once, before React renders, and the counter moves', async (_name, fire) => {
    const clock: MoveClock = { last: -Infinity }
    const seen: number[] = []
    render(<GeometryProbe clock={clock} seen={seen} />)
    await act(async () => {
      vi.advanceTimersByTime(HOLD_MS)
    })
    expect(recent(clock)).toBe(false)
    const before = seen[seen.length - 1]
    fire() // outside act — React has not rendered yet
    expect(recent(clock)).toBe(true)
    await act(async () => {})
    expect(seen[seen.length - 1]).toBeGreaterThan(before)
  })

  it("a box's first size is not a move; a change of it is", async () => {
    const ro = fakeResizeObserver()
    const clock: MoveClock = { last: -Infinity }
    const seen: number[] = []
    render(<GeometryProbe clock={clock} seen={seen} />)
    await act(async () => {})
    const card = screen.getByTestId('card')
    act(() => ro.resize(card, 300))
    expect(recent(clock)).toBe(false)
    const before = seen[seen.length - 1]
    ro.resize(card, 200) // the card re-wrapped
    expect(recent(clock)).toBe(true)
    await act(async () => {})
    expect(seen[seen.length - 1]).toBeGreaterThan(before)
  })

  it('the scroll content is watched — a row added above moves everything below it', async () => {
    const ro = fakeResizeObserver()
    const clock: MoveClock = { last: -Infinity }
    render(<GeometryProbe clock={clock} seen={[]} />)
    await act(async () => {})
    const content = screen.getByTestId('content')
    expect(ro.observers.some(o => !o.disconnected && o.targets.includes(content))).toBe(true)
    act(() => ro.resize(content, 400)) // first size seen — not a move
    expect(recent(clock)).toBe(false)
    ro.resize(content, 430)
    expect(recent(clock)).toBe(true)
  })

  it('under Strict Mode the observer that survives still watches every box', async () => {
    const ro = fakeResizeObserver()
    const clock: MoveClock = { last: -Infinity }
    render(
      <StrictMode>
        <GeometryProbe clock={clock} seen={[]} />
      </StrictMode>,
    )
    await act(async () => {})
    expect(ro.observers.some(o => o.disconnected)).toBe(true)
    const card = screen.getByTestId('card')
    act(() => ro.resize(card, 300))
    await act(async () => {
      vi.advanceTimersByTime(HOLD_MS)
    })
    expect(recent(clock)).toBe(false)
    ro.resize(card, 200)
    expect(recent(clock)).toBe(true)
  })
})

describe('Btn', () => {
  it('a guarded press within the hold of the last move is refused, whatever the look says; after it the press acts', async () => {
    const clock: MoveClock = { last: -Infinity }
    const onClick = vi.fn()
    render(
      <MoveClockContext.Provider value={clock}>
        <Btn guarded onClick={onClick} testId="yes">
          yes
        </Btn>
      </MoveClockContext.Provider>,
    )
    clock.last = performance.now()
    fireEvent.click(screen.getByTestId('yes'))
    expect(onClick).not.toHaveBeenCalled()
    await act(async () => {
      vi.advanceTimersByTime(HOLD_MS)
    })
    fireEvent.click(screen.getByTestId('yes'))
    expect(onClick).toHaveBeenCalledTimes(1)
  })

  it('a focused button that becomes unavailable keeps the keyboard focus — aria-disabled, not disabled — and its press does nothing', () => {
    const onClick = vi.fn()
    const { rerender } = render(
      <Btn onClick={onClick} testId="btn">
        btn
      </Btn>,
    )
    const button = screen.getByTestId('btn')
    button.focus()
    expect(document.activeElement).toBe(button)
    rerender(
      <Btn off onClick={onClick} testId="btn">
        btn
      </Btn>,
    )
    expect(document.activeElement).toBe(button)
    expect(button.hasAttribute('disabled')).toBe(false)
    expect(button.getAttribute('aria-disabled')).toBe('true')
    // ui-rules R16
    expect(button.style.cursor).toBe('default')
    fireEvent.click(button)
    expect(onClick).not.toHaveBeenCalled()
  })

  it('a fixed-width answer button never grows past a narrow slot', () => {
    render(
      <Btn fixed onClick={() => {}} testId="fixed">
        answer
      </Btn>,
    )
    expect(screen.getByTestId('fixed').style.width).not.toBe('')
    expect(screen.getByTestId('fixed').style.maxWidth).toBe('100%')
  })
})

describe('ConfirmBtn', () => {
  function mountConfirm(clock: MoveClock = { last: -Infinity }) {
    const onConfirm = vi.fn()
    render(
      <MoveClockContext.Provider value={clock}>
        <ConfirmBtn onConfirm={onConfirm} warning="warning" testId="two-step">
          act
        </ConfirmBtn>
      </MoveClockContext.Provider>,
    )
    return onConfirm
  }

  it('the first click arms it; a second click within the hold is not taken; an unhurried one acts', async () => {
    const onConfirm = mountConfirm()
    fireEvent.click(screen.getByTestId('two-step'))
    expect(screen.getByTestId('two-step').textContent).toBe(t('peers.confirmAgain'))
    expect(screen.getByRole('alert').textContent).toBe('warning')
    fireEvent.click(screen.getByTestId('two-step'))
    expect(onConfirm).not.toHaveBeenCalled()
    await act(async () => {
      vi.advanceTimersByTime(HOLD_MS)
    })
    fireEvent.click(screen.getByTestId('two-step'))
    expect(onConfirm).toHaveBeenCalledTimes(1)
  })

  it('an armed button disarms after a while, and a click then only arms it again', async () => {
    const onConfirm = mountConfirm()
    fireEvent.click(screen.getByTestId('two-step'))
    await act(async () => {
      vi.advanceTimersByTime(CONFIRM_MS)
    })
    expect(screen.getByTestId('two-step').textContent).toBe('act')
    fireEvent.click(screen.getByTestId('two-step'))
    expect(onConfirm).not.toHaveBeenCalled()
    expect(screen.getByTestId('two-step').textContent).toBe(t('peers.confirmAgain'))
  })

  it('a press right after a move is refused — it does not even arm', async () => {
    const clock: MoveClock = { last: -Infinity }
    mountConfirm(clock)
    clock.last = performance.now()
    fireEvent.click(screen.getByTestId('two-step'))
    await act(async () => {})
    expect(screen.getByTestId('two-step').textContent).toBe('act')
  })
})

describe('the notice for a new ID — by the operation the daemon names (`id_change`)', () => {
  const ID = 'abababababababababababababababababababababababababababababababab'

  it.each([
    ['the tab\'s own [Make a new ID key…] that made a new key', 'peers.regenerateKey', 'new_key', 'regenerated'],
    ['the tab\'s own [Make a new ID key…] the daemon turned into a fresh start', 'peers.regenerateKey', 'fresh', 'startedFresh'],
    ['[Start fresh] on the adopt question', 'peers.approve', 'fresh', 'startedFresh'],
    ['an approved agent new-key request done as a new key', 'peers.approve', 'new_key', 'regenerated'],
    ['an approved agent new-key request done as a fresh start', 'peers.approve', 'fresh', 'startedFresh'],
  ] as const)('%s shows its whole line with the grouped ID', (_, command, idChange, key) => {
    render(<NoticeLine notice={noticeOf(command, { id: ID, id_change: idChange })} />)
    expect(screen.getByRole('status').textContent).toBe(en.peers[key].replace('{id}', groupId(ID)))
  })

  it('an approve without an ID is a plain done', () => {
    expect(noticeOf('peers.approve', { id: null, id_change: null })).toEqual({ kind: 'done' })
  })
})

describe('a refusal line (ADR-0519)', () => {
  it.each([
    ['add', 'pcLink.refusedAdd'],
    ['redial', 'pcLink.refusedRedial'],
    ['addCancel', 'pcLink.refusedAddCancel'],
    ['rename', 'pcLink.refusedRename'],
    ['setAddress', 'pcLink.refusedSetAddress'],
    ['setAddressAfterRename', 'pcLink.refusedSetAddressAfterRename'],
    ['remove', 'pcLink.refusedRemove'],
    ['networkSwitch', 'pcLink.refusedSetting'],
    ['lanName', 'pcLink.refusedSetting'],
    ['methods', 'pcLink.refusedSetting'],
    ['answer', 'pcLink.refusedAnswer'],
    ['ignore', 'pcLink.refusedIgnore'],
    ['newKey', 'pcLink.refusedNewKey'],
  ] as const)('the head of a refused %s says which action did not happen', (op, head) => {
    expect(refusalLine({ code: 'INTERNAL', detail: 'x', tag: op })).toStrictEqual({ head, action: 'pcLink.refusalTryAgain' })
  })

  it.each([
    ['no tag', undefined],
    ['an unknown tag', 'reboot'],
    ['an inherited property name', 'toString'],
  ])('a refusal with %s has the generic head and keeps the code\'s action', (_name, tag) => {
    expect(refusalLine({ code: 'INTERNAL', detail: 'x', ...(tag === undefined ? {} : { tag }) })).toStrictEqual({
      head: 'pcLink.refusedOther',
      action: 'pcLink.refusalTryAgain',
    })
  })

  it.each(['CONFLICT', 'NOT_FOUND', 'INVALID_ARGUMENT', 'INTERNAL'])(
    'an approval used up whose apply failed (%s) replaces the head and has no action',
    code => {
      expect(refusalLine({ code, args: { reason: 'applied_failed' }, detail: 'x', tag: 'answer' })).toStrictEqual({
        head: 'pcLink.refusedAppliedFailed',
      })
    },
  )

  it.each([
    ['asked', 'pcLink.reaskedAsked'],
    ['pending', 'pcLink.reaskedPending'],
    ['not_asked', 'pcLink.reaskedNotAsked'],
  ] as const)('a re-asked request (%s) replaces the head and has no action', (reask, head) => {
    expect(refusalLine({ code: 'CONFLICT', args: { reason: 'reasked', reask, request: 'r2' }, detail: 'x', tag: 'answer' })).toStrictEqual({ head })
  })

  const answer = (code: string | undefined, args?: Record<string, unknown>, tag: PeerOp = 'add') =>
    refusalLine({ ...(code === undefined ? {} : { code }), ...(args === undefined ? {} : { args }), detail: 'x', tag })
  it.each([
    ['CONFLICT, link off', 'CONFLICT', { reason: 'link_off' }, 'pcLink.refusalLinkOff'],
    ['CONFLICT, link down', 'CONFLICT', { reason: 'link_down' }, 'pcLink.refusalLinkDown'],
    ['CONFLICT, no reason', 'CONFLICT', undefined, undefined],
    ['CONFLICT, a reason this build does not know', 'CONFLICT', { reason: 'later' }, undefined],
    ['CONFLICT, a re-ask outcome this build does not know', 'CONFLICT', { reason: 'reasked', reask: 'later' }, undefined],
    ['a link reason on a code it does not go with', 'INTERNAL', { reason: 'link_off' }, 'pcLink.refusalTryAgain'],
    ['a re-ask reason on a code it does not go with', 'INTERNAL', { reason: 'reasked', reask: 'asked' }, 'pcLink.refusalTryAgain'],
    ['NOT_FOUND', 'NOT_FOUND', undefined, 'pcLink.refusalNotListed'],
    ['INTERNAL', 'INTERNAL', undefined, 'pcLink.refusalTryAgain'],
    ['any other code', 'PERMISSION_DENIED', undefined, undefined],
    ['no code', undefined, undefined, undefined],
  ] as const)('%s: the operation\'s head and its action', (_name, code, args, action) => {
    expect(answer(code, args)).toStrictEqual(action === undefined ? { head: 'pcLink.refusedAdd' } : { head: 'pcLink.refusedAdd', action })
  })

  it.each([
    ['add', true],
    ['rename', true],
    ['setAddress', true],
    ['setAddressAfterRename', true],
    ['lanName', true],
    ['methods', true],
    ['redial', false],
    ['addCancel', false],
    ['remove', false],
    ['networkSwitch', false],
    ['answer', false],
    ['ignore', false],
    ['newKey', false],
  ] as const)('INVALID_ARGUMENT on %s asks to check the value only when it sends a typed value', (op, input) => {
    expect(answer('INVALID_ARGUMENT', undefined, op).action).toBe(input ? 'pcLink.refusalCheckValue' : undefined)
  })

  it('the notice shows head, action and the detail as the cause — the cause isolated outside text, no code', () => {
    render(<NoticeLine notice={{ kind: 'failed', refusal: { code: 'INTERNAL', detail: 'disk full', tag: 'remove' } }} />)
    const status = screen.getByRole('status')
    expect(status.textContent).toBe(`${en.pcLink.refusedRemove} ${en.pcLink.refusalTryAgain} disk full`)
    expect(status.querySelector('bdi[data-outside]')?.textContent).toBe('disk full')
  })

  it('a refusal with no detail shows no cause', () => {
    render(<NoticeLine notice={{ kind: 'failed', refusal: { code: 'CONFLICT', detail: '', tag: 'remove' } }} />)
    expect(screen.getByRole('status').textContent).toBe(en.pcLink.refusedRemove)
    expect(screen.getByRole('status').querySelector('bdi')).toBeNull()
  })
})

describe('peerCall (ADR-0519)', () => {
  it('passes the answer through', async () => {
    await expect(peerCall('add', () => Promise.resolve({ entry: 'e1' }))).resolves.toEqual({ entry: 'e1' })
  })

  it('rethrows the same rejection object, its class and fields kept, tagged with the operation', async () => {
    const refused = new BusCommandError({ code: 'NOT_FOUND', message: 'gone', args: { reason: 'applied_failed' } })
    const caught = await peerCall('answer', () => Promise.reject(refused)).catch((e: unknown) => e)
    expect(caught).toBe(refused)
    expect(caught).toBeInstanceOf(BusCommandError)
    expect(caught).toMatchObject({ code: 'NOT_FOUND', message: 'NOT_FOUND: gone', args: { reason: 'applied_failed' }, tag: 'answer' })
  })

  it('a call that throws at once is tagged the same way', async () => {
    const caught = await peerCall('remove', () => {
      throw new Error('no such command')
    }).catch((e: unknown) => e)
    expect(caught).toMatchObject({ message: 'no such command', tag: 'remove' })
  })

  it('a rejection that is not an object becomes an Error with its text, tagged', async () => {
    const caught = await peerCall('ignore', () => Promise.reject('not connected')).catch((e: unknown) => e)
    expect(caught).toBeInstanceOf(Error)
    expect(caught).toMatchObject({ message: 'not connected', tag: 'ignore' })
  })
})

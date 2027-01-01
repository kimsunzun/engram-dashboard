// The shared waiting piece (`docs/conventions/settings-ui-conventions.md` rule 6) on virtual time: the lock, the 1 s label, the outcome
//   classes, the per-RPC deadline of the real `ProtocolClient` over a fake transport, the scope a leave waits on, what the
//   popup says, and unmount.

import { act, cleanup, fireEvent, render, renderHook, screen } from '@testing-library/react'
import { useState } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { BusCommandError, CommandDeadlineError, OutcomeUnknownError, PEER_COMMAND_DEADLINE_MS, type ConnectionState } from '../../api/agentClient'
import { ProtocolClient } from '../../api/protocolClient'
import { SHELL_SENT_OUTCOME_UNKNOWN } from '../../api/tauriTransport'
import type { InboundMessage, Transport } from '../../api/transport'
import { setLanguage } from '../../i18n'
import { en } from '../../i18n/en'
import { ko } from '../../i18n/ko'
import { refusalOf, useDaemonWait, WaitButton, WaitScope, WaitScopeProvider, type DaemonWait, type DaemonWaitOptions, type Refusal, type WaitOutcome, type WaitResult } from './daemonWait'
import { forgetNotices, raised } from './testing/notices'

/** A promise the test settles by hand. */
function deferred<T = unknown>() {
  let resolve!: (v: T) => void
  let reject!: (e: unknown) => void
  const promise = new Promise<T>((res, rej) => {
    resolve = res
    reject = rej
  })
  return { promise, resolve, reject }
}

/** A connected carrier that records what is sent and delivers the replies the test gives it. */
class FakeTransport implements Transport {
  connectionState: ConnectionState = 'connected'
  readonly connectionBand = null
  sent: Array<{ Command: { envelope: { name: string; request_id: string } } }> = []
  private msgCb: ((m: InboundMessage) => void) | null = null
  private stateCb: ((s: ConnectionState) => void) | null = null
  onConnectionStateChange(cb: (s: ConnectionState) => void): () => void {
    this.stateCb = cb
    cb(this.connectionState)
    return () => {}
  }
  /** The link drops (or comes back) — what the carrier tells `ProtocolClient`. */
  setState(s: ConnectionState): void {
    this.connectionState = s
    this.stateCb?.(s)
  }
  onMessage(cb: (m: InboundMessage) => void): () => void {
    this.msgCb = cb
    return () => {}
  }
  /** Set = each send completes when this settles (like `TauriTransport`); `null` = at once. */
  sendCompletion: Promise<void> | null = null
  send(payload: unknown): void | Promise<void> {
    this.sent.push(payload as FakeTransport['sent'][number])
    return this.sendCompletion ?? undefined
  }
  ensureReady(): Promise<void> {
    return Promise.resolve()
  }
  start(): Promise<void> {
    return Promise.resolve()
  }
  close(): void {}
  requestReplay(): Promise<bigint> {
    return Promise.resolve(0n)
  }
  getUsageSnapshot() {
    return Promise.resolve({ socketEpoch: 0, snapshots: [] })
  }
  getCachedPeerState() {
    return Promise.resolve(null)
  }
  getCachedPeerAgents() {
    return Promise.resolve(null)
  }
  /** The daemon's reply to the `n`-th command sent. */
  reply(n: number, outcome: Record<string, unknown>): void {
    const request_id = this.sent[n].Command.envelope.request_id
    this.msgCb?.({ kind: 'control', event: { CommandReply: { reply: { request_id, outcome } } } })
  }
}

/** Runs `ms` of virtual time and everything it makes due, inside React's act. */
async function advance(ms: number): Promise<void> {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms)
  })
}

/** Starts a run inside act and hands back its result promise. */
function start<T>(wait: () => DaemonWait, action: () => Promise<T>, tag?: string): Promise<WaitResult<T>> {
  let p!: Promise<WaitResult<T>>
  act(() => {
    p = wait().run(action, tag)
  })
  return p
}

beforeEach(() => {
  vi.useFakeTimers()
  forgetNotices()
})
afterEach(() => {
  cleanup()
  vi.useRealTimers()
  vi.restoreAllMocks()
})

describe('useDaemonWait — the lock', () => {
  it('waiting from the admitting call; a second run while waiting returns busy and calls nothing', async () => {
    const { result } = renderHook(() => useDaemonWait())
    const first = deferred<string>()
    const p = start(() => result.current, () => first.promise)
    expect(result.current.waiting).toBe(true)
    const second = vi.fn(() => Promise.resolve('second'))
    await expect(result.current.run(second)).resolves.toEqual({ busy: true })
    expect(second).not.toHaveBeenCalled()
    await act(async () => first.resolve('done'))
    await expect(p).resolves.toEqual({ ok: 'done' })
    expect(result.current.waiting).toBe(false)
  })

  it('a second press before the re-render is refused too — the admission is not read from state', async () => {
    const { result } = renderHook(() => useDaemonWait())
    const first = deferred()
    const second = vi.fn(() => Promise.resolve())
    let both!: [Promise<WaitResult<unknown>>, Promise<WaitResult<unknown>>]
    act(() => {
      const run = result.current.run
      both = [run(() => first.promise), run(second)]
    })
    await expect(both[1]).resolves.toEqual({ busy: true })
    expect(second).not.toHaveBeenCalled()
    await act(async () => first.resolve(undefined))
  })

  it('only the group is held: another group runs while this one waits', async () => {
    const { result } = renderHook(() => ({ a: useDaemonWait(), b: useDaemonWait() }))
    const a = deferred()
    start(() => result.current.a, () => a.promise)
    const p = start(() => result.current.b, () => Promise.resolve('b'))
    await act(async () => {})
    await expect(p).resolves.toEqual({ ok: 'b' })
    expect(result.current.a.waiting).toBe(true)
    await act(async () => a.resolve(undefined))
  })

  it('the group stays locked across an action of several steps', async () => {
    const { result } = renderHook(() => useDaemonWait())
    const one = deferred()
    const two = deferred()
    const p = start(
      () => result.current,
      async () => {
        await one.promise
        await two.promise
        return 'both'
      },
    )
    await act(async () => one.resolve(undefined))
    expect(result.current.waiting).toBe(true)
    await expect(result.current.run(() => Promise.resolve())).resolves.toEqual({ busy: true })
    await act(async () => two.resolve(undefined))
    await expect(p).resolves.toEqual({ ok: 'both' })
    expect(result.current.waiting).toBe(false)
  })

  it('no timer of its own: an action that never settles keeps the group waiting past any deadline', async () => {
    const { result } = renderHook(() => useDaemonWait())
    let settled = false
    void start(() => result.current, () => new Promise(() => {})).then(() => {
      settled = true
    })
    await advance(10 * PEER_COMMAND_DEADLINE_MS)
    expect(settled).toBe(false)
    expect(result.current.waiting).toBe(true)
  })
})

describe('useDaemonWait — outcomes', () => {
  it.each(['TIMEOUT', 'OUTCOME_UNKNOWN'])('a daemon %s answer is noAnswer, never failed', async code => {
    const { result } = renderHook(() => useDaemonWait())
    const p = start(() => result.current, () => Promise.reject(new BusCommandError({ code, message: 'x' })))
    await expect(p).resolves.toEqual({ noAnswer: true })
  })

  it('a peerCommand deadline rejection is noAnswer', async () => {
    const { result } = renderHook(() => useDaemonWait())
    const p = start(() => result.current, () => Promise.reject(new CommandDeadlineError('peer.approve', PEER_COMMAND_DEADLINE_MS)))
    await expect(p).resolves.toEqual({ noAnswer: true })
  })

  it('a refusal is failed with its code and detail, and the group is free again', async () => {
    const { result } = renderHook(() => useDaemonWait())
    const p = start(() => result.current, () => Promise.reject(new BusCommandError({ code: 'NOT_FOUND', message: 'no such request' })))
    await expect(p).resolves.toStrictEqual({ failed: { kind: 'failed', refusal: { code: 'NOT_FOUND', detail: 'no such request' } } })
    await act(async () => {})
    expect(result.current.waiting).toBe(false)
  })

  it('an outcome-unknown rejection (the shell sent it and got no reply) is noAnswer', async () => {
    const { result } = renderHook(() => useDaemonWait())
    const p = start(() => result.current, () => Promise.reject(new OutcomeUnknownError(SHELL_SENT_OUTCOME_UNKNOWN)))
    await expect(p).resolves.toEqual({ noAnswer: true })
  })

  it('a rejection where nothing was sent stays failed', async () => {
    const { result } = renderHook(() => useDaemonWait())
    const unsent = 'daemon disconnected — command not sent (safe to resend)'
    const p = start(() => result.current, () => Promise.reject(unsent))
    await expect(p).resolves.toStrictEqual({ failed: { kind: 'failed', refusal: { detail: unsent } } })
  })

  it('a refusal is logged once when it comes, prefixed with the tag its rejection carries', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    const { result, unmount } = renderHook(() => useDaemonWait())
    const refused = Object.assign(new BusCommandError({ code: 'INTERNAL', message: 'disk\nfull' }), { tag: 'remove' })
    const p = start(() => result.current, () => Promise.reject(refused))
    await expect(p).resolves.toStrictEqual({ failed: { kind: 'failed', refusal: { code: 'INTERNAL', detail: 'disk\nfull', tag: 'remove' } } })
    unmount()
    await act(async () => {})
    expect(warn).toHaveBeenCalledTimes(1)
    expect(warn).toHaveBeenCalledWith('[remove] refused:', JSON.stringify('INTERNAL: disk\nfull'))
  })

  it('an untagged refusal is logged under the wait itself, without a code when it has none', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    const { result } = renderHook(() => useDaemonWait())
    await start(() => result.current, () => Promise.reject(new Error('not connected')))
    expect(warn).toHaveBeenCalledTimes(1)
    expect(warn).toHaveBeenCalledWith('[daemonWait] refused:', JSON.stringify('not connected'))
  })
})

describe('refusalOf', () => {
  it('a daemon refusal: its code, its arguments, its text without the code prefix and its tag', () => {
    const e = Object.assign(new BusCommandError({ code: 'CONFLICT', message: 'off', args: { reason: 'link_off' } }), { tag: 'add' })
    expect(refusalOf(e)).toStrictEqual({ code: 'CONFLICT', args: { reason: 'link_off' }, detail: 'off', tag: 'add' })
  })

  it('a daemon refusal with no arguments and no tag carries neither', () => {
    expect(refusalOf(new BusCommandError({ code: 'INTERNAL', message: 'x' }))).toStrictEqual({ code: 'INTERNAL', detail: 'x' })
  })

  it('any other rejection: its text as the detail, no code — a coded-looking text stays as it is', () => {
    expect(refusalOf(Object.assign(new Error('INTERNAL: boom'), { tag: 'remove' }))).toStrictEqual({ detail: 'INTERNAL: boom', tag: 'remove' })
    expect(refusalOf('not sent')).toStrictEqual({ detail: 'not sent' })
  })
})

describe('useDaemonWait over the real peerCommand deadline', () => {
  it('noAnswer at the 10 s deadline, not before; an answer after it changes nothing', async () => {
    const t = new FakeTransport()
    const client = new ProtocolClient(t)
    const { result } = renderHook(() => useDaemonWait())
    const p = start(() => result.current, () => client.peerCommand('peer.approve', { request: 'r1' }))
    await act(async () => {})
    expect(t.sent).toHaveLength(1)
    let outcome: WaitResult<unknown> | null = null
    void p.then(r => {
      outcome = r
    })
    await advance(PEER_COMMAND_DEADLINE_MS - 1)
    expect(outcome).toBeNull()
    expect(result.current.waiting).toBe(true)
    await advance(1)
    expect(outcome).toEqual({ noAnswer: true })
    expect(result.current.waiting).toBe(false)
    await act(async () => t.reply(0, { Ok: { outcome: 'applied' } }))
    expect(outcome).toEqual({ noAnswer: true })
    expect(result.current.waiting).toBe(false)
  })

  it('the connection dropping while a peerCommand waits is noAnswer at once', async () => {
    const t = new FakeTransport()
    const client = new ProtocolClient(t)
    const { result } = renderHook(() => useDaemonWait())
    const p = start(() => result.current, () => client.peerCommand('peer.approve', { request: 'r1' }))
    await act(async () => {})
    expect(t.sent).toHaveLength(1)
    await act(async () => t.setState('reconnecting'))
    await expect(p).resolves.toEqual({ noAnswer: true })
    expect(result.current.waiting).toBe(false)
  })

  it('the connection dropping while the send is still in progress, then the shell saying not connected, is failed', async () => {
    const t = new FakeTransport()
    const send = deferred<void>()
    t.sendCompletion = send.promise
    const client = new ProtocolClient(t)
    const { result } = renderHook(() => useDaemonWait())
    const p = start(() => result.current, () => client.peerCommand('peer.approve', { request: 'r1' }))
    await act(async () => {})
    await act(async () => t.setState('reconnecting'))
    expect(result.current.waiting).toBe(true)
    const notConnected = 'not connected to the daemon — no commands are taken now (the caller decides when to retry)'
    await act(async () => send.reject(notConnected))
    await expect(p).resolves.toStrictEqual({ failed: { kind: 'failed', refusal: { detail: notConnected } } })
  })

  it('a daemon TIMEOUT settles its RPC at once, before the client deadline', async () => {
    const t = new FakeTransport()
    const client = new ProtocolClient(t)
    const { result } = renderHook(() => useDaemonWait())
    const p = start(() => result.current, () => client.peerCommand('peer.approve', { request: 'r1' }))
    await advance(8000)
    expect(result.current.waiting).toBe(true)
    await act(async () => t.reply(0, { Err: { code: 'TIMEOUT', message: 'the owner did not answer before the deadline' } }))
    await expect(p).resolves.toEqual({ noAnswer: true })
    expect(result.current.waiting).toBe(false)
  })

  it('two RPCs in a row each get their own 10 s while the group stays locked', async () => {
    const t = new FakeTransport()
    const client = new ProtocolClient(t)
    const { result } = renderHook(() => useDaemonWait())
    let outcome: WaitResult<unknown> | null = null
    void start(
      () => result.current,
      async () => {
        await client.peerCommand('peer.edit', { id: 'a', new_name: 'n' })
        return client.peerCommand('peer.edit', { id: 'a', address: 'x' })
      },
    ).then(r => {
      outcome = r
    })
    await advance(9000)
    await act(async () => t.reply(0, { Ok: {} }))
    expect(t.sent).toHaveLength(2)
    // 18.5 s since the press — past one 10 s budget for the whole action, within the second RPC's own 10 s.
    await advance(9500)
    expect(outcome).toBeNull()
    expect(result.current.waiting).toBe(true)
    await expect(result.current.run(() => Promise.resolve())).resolves.toEqual({ busy: true })
    await advance(PEER_COMMAND_DEADLINE_MS - 9500)
    expect(outcome).toEqual({ noAnswer: true })
  })
})

describe('WaitButton — the label', () => {
  function Group({ action }: { action: () => Promise<unknown> }) {
    const wait = useDaemonWait()
    const [seen, setSeen] = useState('')
    return (
      <>
        <WaitButton wait={wait} action={action} label="Save" busyLabel="Saving…" testId="save" onOutcome={r => setSeen(Object.keys(r)[0])} />
        <WaitButton wait={wait} action={action} label="Discard" busyLabel="Discarding…" testId="discard" />
        <output data-testid="seen">{seen}</output>
      </>
    )
  }

  it('off at once; no label change before 1 s; the pressed button shows "<Verb>ing…" with a spinner at 1 s', async () => {
    const answer = deferred()
    render(<Group action={() => answer.promise} />)
    const save = screen.getByTestId('save')
    const discard = screen.getByTestId('discard')
    act(() => {
      fireEvent.click(save)
    })
    expect(save.getAttribute('aria-disabled')).toBe('true')
    expect(discard.getAttribute('aria-disabled')).toBe('true')
    expect(vi.getTimerCount()).toBe(1) // the label timer is armed
    await advance(999)
    expect(save.textContent).toBe('Save')
    expect(save.querySelector('svg')).toBeNull()
    await advance(1)
    expect(save.textContent).toBe('Saving…')
    expect(save.querySelector('svg')).not.toBeNull()
    expect(discard.textContent).toBe('Discard')
    await act(async () => answer.resolve('fine'))
    expect(save.textContent).toBe('Save')
    expect(save.getAttribute('aria-disabled')).toBeNull()
    expect(screen.getByTestId('seen').textContent).toBe('ok')
  })

  it('after unmount onOutcome is not called, and the refusal is logged once', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    const answer = deferred()
    const onOutcome = vi.fn()
    function One() {
      const wait = useDaemonWait()
      return <WaitButton wait={wait} action={() => answer.promise} label="Save" busyLabel="Saving…" testId="save" onOutcome={onOutcome} />
    }
    const { unmount } = render(<One />)
    act(() => {
      fireEvent.click(screen.getByTestId('save'))
    })
    unmount()
    await act(async () => answer.reject(new BusCommandError({ code: 'CONFLICT', message: 'x' })))
    expect(onOutcome).not.toHaveBeenCalled()
    // ADR-0519: the refusal's own line, once — not again as a late outcome.
    expect(warn).toHaveBeenCalledTimes(1)
    expect(warn).toHaveBeenCalledWith('[daemonWait] refused:', JSON.stringify('CONFLICT: x'))
  })

  it('a button unmounted while its group stays mounted does not call onOutcome, and logs the outcome once', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    const answer = deferred()
    const onOutcome = vi.fn()
    function Holder({ shown }: { shown: boolean }) {
      const wait = useDaemonWait()
      return (
        <>
          {shown && <WaitButton wait={wait} action={() => answer.promise} label="Save" busyLabel="Saving…" testId="save" onOutcome={onOutcome} />}
          <output data-testid="waiting">{String(wait.waiting)}</output>
        </>
      )
    }
    const { rerender } = render(<Holder shown />)
    act(() => {
      fireEvent.click(screen.getByTestId('save'))
    })
    rerender(<Holder shown={false} />)
    await act(async () => answer.reject(new CommandDeadlineError('peer.add', PEER_COMMAND_DEADLINE_MS)))
    expect(onOutcome).not.toHaveBeenCalled()
    expect(screen.getByTestId('waiting').textContent).toBe('false')
    expect(warn).toHaveBeenCalledTimes(1)
    expect(warn).toHaveBeenCalledWith(
      '[daemonWait] outcome after its button unmounted:',
      'noAnswer',
      JSON.stringify(new CommandDeadlineError('peer.add', PEER_COMMAND_DEADLINE_MS).message),
    )
  })

  it('settled while mounted, unmounted before the button hears of it: logged once, by the button', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    const scope = new WaitScope()
    const answer = deferred()
    const onOutcome = vi.fn()
    function One() {
      const wait = useDaemonWait()
      return <WaitButton wait={wait} action={() => answer.promise} label="Save" busyLabel="Saving…" testId="save" onOutcome={onOutcome} />
    }
    const { unmount } = render(
      <WaitScopeProvider scope={scope}>
        <One />
      </WaitScopeProvider>,
    )
    act(() => {
      fireEvent.click(screen.getByTestId('save'))
    })
    // No answer: a refusal is logged when it comes (`run`), so only a late no-answer is the button's to log.
    answer.reject(new CommandDeadlineError('peer.add', PEER_COMMAND_DEADLINE_MS))
    // The hook settles (leaving the scope) while mounted; the button's continuation is queued after that.
    for (let i = 0; scope.inFlight().length > 0; i++) {
      if (i === 50) throw new Error('the run never settled')
      await Promise.resolve()
    }
    unmount()
    await act(async () => {})
    expect(onOutcome).not.toHaveBeenCalled()
    expect(warn).toHaveBeenCalledTimes(1)
    expect(warn).toHaveBeenCalledWith(
      '[daemonWait] outcome after its button unmounted:',
      'noAnswer',
      JSON.stringify(new CommandDeadlineError('peer.add', PEER_COMMAND_DEADLINE_MS).message),
    )
  })

  it('a press while the group waits sends nothing', async () => {
    const answer = deferred()
    const action = vi.fn(() => answer.promise)
    render(<Group action={action} />)
    act(() => {
      fireEvent.click(screen.getByTestId('save'))
    })
    act(() => {
      fireEvent.click(screen.getByTestId('discard'))
      fireEvent.click(screen.getByTestId('save'))
    })
    expect(action).toHaveBeenCalledTimes(1)
    await act(async () => answer.resolve(undefined))
  })
})

describe('WaitScope — what a leave waits on', () => {
  it('a run joins when run() admits it and leaves with its outcome; a busy run adds nothing', async () => {
    const scope = new WaitScope()
    const { result } = renderHook(() => useDaemonWait(), {
      wrapper: ({ children }) => <WaitScopeProvider scope={scope}>{children}</WaitScopeProvider>,
    })
    const answer = deferred()
    let open: ReturnType<WaitScope['inFlight']> = []
    let atActionStart = -1
    act(() => {
      void result.current.run(() => {
        atActionStart = scope.inFlight().length // registered at admission, before the action runs
        return answer.promise
      })
      open = scope.inFlight()
      void result.current.run(() => Promise.resolve())
    })
    expect(atActionStart).toBe(1)
    expect(open).toHaveLength(1)
    expect(scope.inFlight()).toHaveLength(1)
    await act(async () => answer.reject(new CommandDeadlineError('peer.add', PEER_COMMAND_DEADLINE_MS)))
    await expect(open[0]).resolves.toBe('noAnswer')
    expect(scope.inFlight()).toHaveLength(0)
  })

  it.each([
    ['ok', () => Promise.resolve('x')],
    ['failed', () => Promise.reject(new BusCommandError({ code: 'CONFLICT', message: 'x' }))],
    ['noAnswer', () => Promise.reject(new CommandDeadlineError('peer.add', PEER_COMMAND_DEADLINE_MS))],
  ])('the scope reads how a run ended: %s', async (expected, action) => {
    const scope = new WaitScope()
    const { result } = renderHook(() => useDaemonWait(), {
      wrapper: ({ children }) => <WaitScopeProvider scope={scope}>{children}</WaitScopeProvider>,
    })
    let open: ReturnType<WaitScope['inFlight']> = []
    act(() => {
      void result.current.run(action)
      open = scope.inFlight()
    })
    await act(async () => {})
    await expect(open[0]).resolves.toBe(expected)
  })
})

// ADR-0607 decisions 4 · 5 · 6
describe('what the popup says of a run that did not land', () => {
  const refusal = () => Promise.reject(new BusCommandError({ code: 'CONFLICT', message: 'the daemon says no' }))
  const noAnswer = () => Promise.reject(new CommandDeadlineError('peer.add', PEER_COMMAND_DEADLINE_MS))
  const ran = async (action: () => Promise<unknown>, options?: DaemonWaitOptions, scope = new WaitScope()) => {
    const { result } = renderHook(() => useDaemonWait(options), {
      wrapper: ({ children }) => <WaitScopeProvider scope={scope}>{children}</WaitScopeProvider>,
    })
    await act(async () => void result.current.run(action))
  }

  it.each([
    ['a refusal', refusal, 'commandFailed'],
    ['no connection', () => Promise.reject(new Error('not connected')), 'commandFailed'],
    ['no answer', noAnswer, 'commandNoAnswer'],
  ] as const)('%s, in both languages, without the daemon\'s words; a control that asks for nothing has it', async (_name, action, key) => {
    await ran(action)
    expect(raised()).toEqual([en.ui[key]])
    try {
      act(() => setLanguage('ko'))
      expect(raised()).toEqual([ko.ui[key]])
    } finally {
      act(() => setLanguage('en'))
    }
  })

  it('one that landed: nothing; the same again: once', async () => {
    await ran(() => Promise.resolve())
    expect(raised()).toEqual([])
    await ran(refusal)
    await ran(refusal)
    expect(raised()).toEqual([en.ui.commandFailed])
  })

  it('nothing where the caller says it: here, by a state, or this refusal only', async () => {
    await ran(refusal, { saidBy: 'here' })
    await ran(noAnswer, { saidBy: 'state' })
    const refused = vi.fn(({ refusal: why }: { refusal?: Refusal }) => why?.code === 'CONFLICT')
    await ran(refusal, { saidBy: refused })
    expect(raised()).toEqual([])
    await ran(noAnswer, { saidBy: refused })
    expect(raised()).toEqual([en.ui.commandNoAnswer])
    expect(refused.mock.calls).toEqual([[{ there: true, refusal: { code: 'CONFLICT', detail: 'the daemon says no' } }], [{ there: true }]])
  })

  it('nothing while a leave that waits for the run is asked: that gets it, but for one said at its control', async () => {
    const takes = vi.fn((_run: Promise<WaitOutcome>, _came: string) => true)
    const scope = new WaitScope(takes)
    await ran(refusal, { saidBy: 'here' }, scope)
    expect(takes).not.toHaveBeenCalled()
    await ran(refusal, undefined, scope)
    await ran(noAnswer, undefined, scope)
    expect(takes.mock.calls.map(([, came]) => came)).toEqual(['failed', 'noAnswer'])
    expect(raised()).toEqual([])
  })

  it.each([
    ['here', [en.ui.commandFailed]],
    ['state', []],
  ] as const)('after the control has gone "%s" says %j', async (saidBy, words) => {
    const { result, unmount } = renderHook(() => useDaemonWait({ saidBy }))
    const answer = deferred()
    const p = start(() => result.current, () => answer.promise)
    unmount()
    answer.reject(new BusCommandError({ code: 'CONFLICT', message: 'x' }))
    await p
    expect(raised()).toEqual(words)
  })
})

describe('after unmount', () => {
  it('with shownWhile true, a run outlives its control: it stays in the scope until its outcome and is not logged', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    const info = vi.spyOn(console, 'info').mockImplementation(() => {})
    const scope = new WaitScope()
    const owner = { mounted: true }
    const { result, unmount } = renderHook(() => useDaemonWait({ shownWhile: () => owner.mounted }), {
      wrapper: ({ children }) => <WaitScopeProvider scope={scope}>{children}</WaitScopeProvider>,
    })
    const answer = deferred()
    const p = start(() => result.current, () => answer.promise)
    unmount()
    expect(vi.getTimerCount()).toBe(0)
    expect(scope.inFlight()).toHaveLength(1)
    const open = scope.inFlight()[0]
    // No answer — the outcome the unmount log would report, were the panel not there.
    answer.reject(new CommandDeadlineError('peer.ignore', PEER_COMMAND_DEADLINE_MS))
    await expect(p).resolves.toStrictEqual({ noAnswer: true })
    await expect(open).resolves.toBe('noAnswer')
    expect(scope.inFlight()).toHaveLength(0)
    expect(warn).not.toHaveBeenCalled()
    expect(info).not.toHaveBeenCalled()
  })

  it('with shownWhile, an outcome that comes after its owner went too is logged as late', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    const owner = { mounted: true }
    const { result, unmount } = renderHook(() => useDaemonWait({ shownWhile: () => owner.mounted }))
    const answer = deferred()
    const p = start(() => result.current, () => answer.promise)
    unmount()
    owner.mounted = false
    answer.reject(new CommandDeadlineError('peer.ignore', PEER_COMMAND_DEADLINE_MS))
    await expect(p).resolves.toEqual({ noAnswer: true })
    expect(warn).toHaveBeenCalledWith('[daemonWait] outcome after its control unmounted:', 'noAnswer', expect.any(String))
  })

  it('the label timer clears, the run leaves its scope, and a failure is logged and in the popup', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    const scope = new WaitScope()
    const { result, unmount } = renderHook(() => useDaemonWait(), {
      wrapper: ({ children }) => <WaitScopeProvider scope={scope}>{children}</WaitScopeProvider>,
    })
    const answer = deferred()
    const p = start(() => result.current, () => answer.promise)
    expect(vi.getTimerCount()).toBe(1)
    expect(scope.inFlight()).toHaveLength(1)
    unmount()
    expect(vi.getTimerCount()).toBe(0)
    expect(scope.inFlight()).toHaveLength(0)
    answer.reject(new BusCommandError({ code: 'NOT_FOUND', message: 'gone' }))
    await expect(p).resolves.toStrictEqual({ failed: { kind: 'failed', refusal: { code: 'NOT_FOUND', detail: 'gone' } } })
    expect(warn).toHaveBeenCalledTimes(1)
    expect(warn).toHaveBeenCalledWith('[daemonWait] refused:', JSON.stringify('NOT_FOUND: gone'))
    expect(raised()).toEqual([en.ui.commandFailed])
  })
})

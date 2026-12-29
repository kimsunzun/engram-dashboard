// Listen first, then read: the order, the retries, and what a disposed or a refused registration still does (ADR-0102).

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const tauri = vi.hoisted(() => ({ listen: vi.fn(async (..._args: unknown[]) => () => {}) }))
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }))
vi.mock('@tauri-apps/api/event', () => ({ listen: tauri.listen }))
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ label: 'popup-7' }) }))

import { listenThen, readRetried, shellIpc, windowIpc } from './shellMirror'

/** The waits between the four tries of `retryAsync` (150 + 300 + 600 ms), with some to spare. */
const RETRIES_DONE_MS = 1100

let warn: ReturnType<typeof vi.spyOn>
let error: ReturnType<typeof vi.spyOn>
beforeEach(() => {
  vi.useFakeTimers()
  warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
  error = vi.spyOn(console, 'error').mockImplementation(() => {})
})
afterEach(() => {
  vi.useRealTimers()
  vi.restoreAllMocks()
})

/** A registration the test settles; `refusals` = how many tries are refused first. */
function registration(refusals = 0) {
  const release = vi.fn()
  let handler: ((payload: string) => void) | undefined
  let open = () => {}
  const gate = new Promise<void>(resolve => (open = resolve))
  const listen = vi.fn(async (_event: string, h: (payload: string) => void) => {
    if (listen.mock.calls.length <= refusals) throw new Error('not ready')
    handler = h
    await gate
    return release
  })
  return { listen, release, open: () => open(), emit: (payload: string) => handler!(payload) }
}

function start(r: ReturnType<typeof registration>) {
  const seen: string[] = []
  const next = vi.fn()
  const dispose = listenThen({ tag: 'test', event: 'x:changed', listen: r.listen, onEvent: p => seen.push(p), deaf: 'deaf' }, next)
  return { seen, next, dispose }
}

describe('listenThen', () => {
  it('goes on only once the registration is over', async () => {
    const r = registration()
    const { seen, next } = start(r)
    await vi.advanceTimersByTimeAsync(0)
    expect(r.listen).toHaveBeenCalledWith('x:changed', expect.any(Function))
    expect(next).not.toHaveBeenCalled()
    r.open()
    await vi.advanceTimersByTimeAsync(0)
    expect(next).toHaveBeenCalledExactlyOnceWith(true, expect.any(Function))
    r.emit('a')
    expect(seen).toEqual(['a'])
  })

  it('tries a refused registration again', async () => {
    const r = registration(2)
    r.open()
    const { seen, next } = start(r)
    await vi.advanceTimersByTimeAsync(RETRIES_DONE_MS)
    expect(r.listen).toHaveBeenCalledTimes(3)
    expect(next).toHaveBeenCalledExactlyOnceWith(true, expect.any(Function))
    expect(warn).toHaveBeenCalledTimes(2)
    expect(error).not.toHaveBeenCalled()
    r.emit('a')
    expect(seen).toEqual(['a'])
  })

  it('goes on without a listener once every try was refused, and says so as an error', async () => {
    const r = registration(Infinity)
    const { next } = start(r)
    await vi.advanceTimersByTimeAsync(RETRIES_DONE_MS)
    expect(r.listen).toHaveBeenCalledTimes(4)
    expect(next).toHaveBeenCalledExactlyOnceWith(false, expect.any(Function))
    expect(error).toHaveBeenCalledTimes(1)
  })

  it('disposed while registering: releases the late registration, drops its events and does not go on', async () => {
    const r = registration()
    const { seen, next, dispose } = start(r)
    dispose()
    r.emit('a')
    r.open()
    await vi.advanceTimersByTimeAsync(0)
    expect(r.release).toHaveBeenCalledTimes(1)
    expect(seen).toEqual([])
    expect(next).not.toHaveBeenCalled()
  })

  it('disposed between two tries: does not try again or go on, and logs no failure', async () => {
    const r = registration(Infinity)
    const { next, dispose } = start(r)
    await vi.advanceTimersByTimeAsync(0)
    dispose()
    await vi.advanceTimersByTimeAsync(RETRIES_DONE_MS)
    expect(r.listen).toHaveBeenCalledTimes(1)
    expect(next).not.toHaveBeenCalled()
    expect(error).not.toHaveBeenCalled()
  })

  it('disposed once listening: releases, tells what runs after it, and drops a late event', async () => {
    const r = registration()
    r.open()
    const { seen, next, dispose } = start(r)
    await vi.advanceTimersByTimeAsync(0)
    const isCancelled = next.mock.calls[0][1] as () => boolean
    expect(isCancelled()).toBe(false)
    dispose()
    dispose()
    r.emit('late')
    expect(isCancelled()).toBe(true)
    expect(r.release).toHaveBeenCalledTimes(1)
    expect(seen).toEqual([])
  })
})

describe('readRetried', () => {
  const setUp = (read: () => Promise<string>, isCancelled = () => false) => {
    const onAnswer = vi.fn()
    const onUnread = vi.fn()
    void readRetried({ tag: 'test', cmd: 'x_get', read, onAnswer, unread: 'unread', onUnread, isCancelled })
    return { onAnswer, onUnread }
  }

  it('tries a failed read again and gives the answer', async () => {
    const read = vi.fn(async () => 'v').mockRejectedValueOnce(new Error('not ready'))
    const { onAnswer, onUnread } = setUp(read)
    await vi.advanceTimersByTimeAsync(RETRIES_DONE_MS)
    expect(onAnswer).toHaveBeenCalledExactlyOnceWith('v')
    expect(onUnread).not.toHaveBeenCalled()
    expect(error).not.toHaveBeenCalled()
  })

  it('tells of the failure once every try failed', async () => {
    const { onAnswer, onUnread } = setUp(() => Promise.reject(new Error('down')))
    await vi.advanceTimersByTimeAsync(RETRIES_DONE_MS)
    expect(onAnswer).not.toHaveBeenCalled()
    expect(onUnread).toHaveBeenCalledTimes(1)
    expect(error).toHaveBeenCalledTimes(1)
  })

  it.each([
    ['answer', () => Promise.resolve('v')],
    ['failure', () => Promise.reject(new Error('down'))],
  ])('an %s after the cancel reaches nobody', async (_what, read) => {
    let cancelled = false
    const { onAnswer, onUnread } = setUp(read, () => cancelled)
    cancelled = true
    await vi.advanceTimersByTimeAsync(RETRIES_DONE_MS)
    expect(onAnswer).not.toHaveBeenCalled()
    expect(onUnread).not.toHaveBeenCalled()
    expect(error).not.toHaveBeenCalled()
  })
})

it('windowIpc listens for this window alone, shellIpc for every window', async () => {
  const heard: unknown[] = []
  await windowIpc.listen('a', p => heard.push(p))
  await shellIpc.listen('b', p => heard.push(p))
  expect(tauri.listen.mock.calls.map(([event, , ...options]) => [event, ...options])).toEqual([['a', { target: 'popup-7' }], ['b']])
  for (const [, handler] of tauri.listen.mock.calls) (handler as (e: unknown) => void)({ payload: 1 })
  expect(heard).toEqual([1, 1])
})

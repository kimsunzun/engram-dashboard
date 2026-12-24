import { afterEach, describe, expect, it, vi } from 'vitest'

import type { LibraryReferenceGraphOk } from '../../api/busTypes'
import type { Trigger } from '../libraryTriggers'
import { startGraphSource } from './graphSource'

function deferred<T>() {
  let resolve!: (v: T) => void
  let reject!: (e: unknown) => void
  const promise = new Promise<T>((res, rej) => {
    resolve = res
    reject = rej
  })
  return { promise, resolve, reject }
}

const flush = () => new Promise(r => setTimeout(r, 0))
const reply = (tag: string): LibraryReferenceGraphOk => ({ nodes: [{ id: tag, kind: 'Agent', name: tag }], edges: [] })

/** A trigger the test fires by hand, recording when it was subscribed. */
function manualTrigger(log: string[], name: string) {
  let fire: (() => void) | null = null
  const trigger: Trigger = f => {
    log.push(`subscribe:${name}`)
    fire = f
    return () => {
      log.push(`release:${name}`)
      fire = null
    }
  }
  return { trigger, fire: () => fire?.() }
}

describe('startGraphSource', () => {
  afterEach(() => vi.restoreAllMocks())

  it('subscribes every trigger before the first fetch', async () => {
    const log: string[] = []
    const a = manualTrigger(log, 'a')
    const b = manualTrigger(log, 'b')
    startGraphSource({
      fetch: async () => {
        log.push('fetch')
        return reply('x')
      },
      triggers: [a.trigger, b.trigger],
      onReply: () => {},
      onError: () => {},
    })
    expect(log).toEqual(['subscribe:a', 'subscribe:b', 'fetch'])
  })

  it('runs one fetch at a time: triggers during a fetch mark dirty and one more fetch follows; every reply is applied', async () => {
    const log: string[] = []
    const t = manualTrigger(log, 't')
    const calls: ReturnType<typeof deferred<LibraryReferenceGraphOk>>[] = []
    const replies: string[] = []
    startGraphSource({
      fetch: () => {
        const d = deferred<LibraryReferenceGraphOk>()
        calls.push(d)
        return d.promise
      },
      triggers: [t.trigger],
      onReply: r => replies.push(r.nodes[0].id),
      onError: () => {},
    })
    expect(calls).toHaveLength(1)
    t.fire()
    t.fire()
    expect(calls).toHaveLength(1)
    calls[0].resolve(reply('first'))
    await flush()
    expect(calls).toHaveLength(2)
    calls[1].resolve(reply('second'))
    await flush()
    expect(calls).toHaveLength(2)
    expect(replies).toEqual(['first', 'second'])
  })

  it('retries a failed fetch once, then reports the error and fetches again on the next trigger', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    const log: string[] = []
    const t = manualTrigger(log, 't')
    const fetch = vi.fn().mockRejectedValueOnce(new Error('one')).mockRejectedValueOnce(new Error('two'))
    const onError = vi.fn()
    const onReply = vi.fn()
    startGraphSource({ fetch, triggers: [t.trigger], onReply, onError })
    await flush()
    expect(fetch).toHaveBeenCalledTimes(2)
    expect(onError).toHaveBeenCalledTimes(1)
    expect((onError.mock.calls[0][0] as Error).message).toBe('two')
    expect(onReply).not.toHaveBeenCalled()
    fetch.mockResolvedValueOnce(reply('back'))
    t.fire()
    await flush()
    expect(onReply).toHaveBeenCalledTimes(1)
  })

  it('a retry that succeeds reports no error', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    const fetch = vi.fn().mockRejectedValueOnce(new Error('blip')).mockResolvedValueOnce(reply('ok'))
    const onError = vi.fn()
    const onReply = vi.fn()
    startGraphSource({ fetch, triggers: [], onReply, onError })
    await flush()
    expect(onError).not.toHaveBeenCalled()
    expect(onReply).toHaveBeenCalledTimes(1)
  })

  it('a trigger during a failing fetch still runs one more fetch after the error', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    const log: string[] = []
    const t = manualTrigger(log, 't')
    const first = deferred<LibraryReferenceGraphOk>()
    const fetch = vi
      .fn()
      .mockReturnValueOnce(first.promise)
      .mockRejectedValueOnce(new Error('again'))
      .mockResolvedValueOnce(reply('after'))
    const onError = vi.fn()
    const onReply = vi.fn()
    startGraphSource({ fetch, triggers: [t.trigger], onReply, onError })
    t.fire()
    first.reject(new Error('down'))
    await flush()
    await flush()
    expect(onError).toHaveBeenCalledTimes(1)
    expect(fetch).toHaveBeenCalledTimes(3)
    expect(onReply).toHaveBeenCalledTimes(1)
  })

  it('a failure that lands after stop is not retried', async () => {
    const d = deferred<LibraryReferenceGraphOk>()
    const fetch = vi.fn(() => d.promise)
    const onError = vi.fn()
    const stop = startGraphSource({ fetch, triggers: [], onReply: () => {}, onError })
    stop()
    d.reject(new Error('late'))
    await flush()
    expect(fetch).toHaveBeenCalledTimes(1)
    expect(onError).not.toHaveBeenCalled()
  })

  it('stop releases every trigger and ignores a reply that lands later', async () => {
    const log: string[] = []
    const t = manualTrigger(log, 't')
    const d = deferred<LibraryReferenceGraphOk>()
    const onReply = vi.fn()
    const stop = startGraphSource({ fetch: () => d.promise, triggers: [t.trigger], onReply, onError: () => {} })
    stop()
    expect(log).toContain('release:t')
    d.resolve(reply('late'))
    await flush()
    expect(onReply).not.toHaveBeenCalled()
  })
})

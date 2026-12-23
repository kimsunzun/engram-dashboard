// runtimeStore — the floor rule of ADR-0475 decision 27 (one rule for pushes and answers, on the shell's socket marker) and when it asks `runtime.status`.

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { RuntimeReading } from '../api/agentClient'
import type { RuntimeSnapshot } from '../api/types'

const runtimeStatus = vi.hoisted(() => vi.fn<() => Promise<RuntimeReading>>())
vi.mock('../api/clientFactory', () => ({ agentClient: { runtimeStatus } }))

import { useRuntimeStore } from './runtimeStore'

function snap(revision: number, path = 'C:/node'): RuntimeSnapshot {
  return {
    revision,
    node: { state: 'Ready', reason: null, url: null, path, bytes: null, total: null },
    adapters: [],
  }
}

const reading = (socketEpoch: number, revision: number, path?: string): RuntimeReading => ({ socketEpoch, snapshot: snap(revision, path) })
const held = () => useRuntimeStore.getState().snapshot?.revision ?? null
const merge = (r: RuntimeReading) => useRuntimeStore.getState().merge(r)

beforeEach(() => {
  useRuntimeStore.setState({ snapshot: null, socketEpoch: 0, revision: null, answered: false })
  runtimeStatus.mockReset()
})
afterEach(() => {
  vi.restoreAllMocks()
})

describe('runtimeStore.merge — the floor per socket marker (same rule as usageStore)', () => {
  it('on one connection the largest revision wins; an equal one is taken', () => {
    merge(reading(1, 3))
    merge(reading(1, 2))
    expect(held()).toBe(3)
    // An equal revision replaces the held copy (it is the same state read later).
    merge(reading(1, 3, 'C:/later'))
    expect(useRuntimeStore.getState().snapshot?.node.path).toBe('C:/later')
    merge(reading(1, 5))
    expect(held()).toBe(5)
  })

  // The named case of ADR-0475 decision 27: the push of a new socket lands before that socket's older answer.
  it('on a new connection, a push that arrives before an older-revision answer of the same connection drops the answer', () => {
    merge(reading(1, 9))
    merge(reading(2, 4)) // the new socket's push — the daemon restarted, so its revision is smaller
    merge(reading(2, 2)) // the same socket's answer, made before that push
    expect(held()).toBe(4)
  })

  it('a newer marker resets the floor (the daemon restarts its revision at 0)', () => {
    merge(reading(1, 9))
    merge(reading(2, 0))
    expect(held()).toBe(0)
    expect(useRuntimeStore.getState().socketEpoch).toBe(2)
  })

  it('marker 0 (unknown) keeps the held marker and meets its floor', () => {
    merge(reading(3, 5))
    merge(reading(0, 4))
    expect(held()).toBe(5)
    merge(reading(0, 6))
    expect(held()).toBe(6)
    expect(useRuntimeStore.getState().socketEpoch).toBe(3)
  })

  it('a reading of an older socket is dropped whatever its revision', () => {
    merge(reading(2, 1))
    merge(reading(1, 50))
    expect(held()).toBe(1)
  })
})

describe('runtimeStore — when runtime.status is asked', () => {
  it('a watch asks once; a reconnect asks again only while a panel watches', async () => {
    runtimeStatus.mockResolvedValue(reading(1, 1))
    const { connected, watch } = useRuntimeStore.getState()
    connected()
    expect(runtimeStatus).not.toHaveBeenCalled()

    const release = watch()
    await vi.waitFor(() => expect(held()).toBe(1))
    expect(runtimeStatus).toHaveBeenCalledTimes(1)

    runtimeStatus.mockResolvedValue(reading(2, 0))
    connected()
    await vi.waitFor(() => expect(useRuntimeStore.getState().socketEpoch).toBe(2))
    expect(held()).toBe(0)
    expect(runtimeStatus).toHaveBeenCalledTimes(2)

    release()
    release() // a second release does not count twice
    connected()
    expect(runtimeStatus).toHaveBeenCalledTimes(2)
  })

  // A cached state may be an older connection's: `answered` (what lets a panel stop polling) waits for an answer asked after the last watch or reconnect.
  it('answered is lowered by a watch or reconnect, stays down after a failed ask, and an answer to an ask from before the last round does not raise it', async () => {
    let resolveOld: ((r: RuntimeReading) => void) | undefined
    runtimeStatus.mockImplementationOnce(() => new Promise(res => (resolveOld = res)))
    useRuntimeStore.setState({ answered: true })
    const release = useRuntimeStore.getState().watch()
    expect(useRuntimeStore.getState().answered).toBe(false)

    // The reconnect starts a new round; its ask fails.
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    runtimeStatus.mockRejectedValueOnce(new Error('connection lost'))
    useRuntimeStore.getState().connected()
    await vi.waitFor(() => expect(warn).toHaveBeenCalled())
    // The first round's answer comes back late — not this round's.
    resolveOld!(reading(1, 1))
    await vi.waitFor(() => expect(held()).toBe(1))
    expect(useRuntimeStore.getState().answered).toBe(false)

    runtimeStatus.mockResolvedValueOnce(reading(2, 0))
    await useRuntimeStore.getState().refresh()
    expect(useRuntimeStore.getState().answered).toBe(true)
    release()
  })

  it('a refused or dropped answer keeps the held snapshot and does not throw', async () => {
    merge(reading(1, 3))
    runtimeStatus.mockRejectedValue(new Error('connection lost'))
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    await expect(useRuntimeStore.getState().refresh()).resolves.toBeUndefined()
    expect(held()).toBe(3)
    expect(warn).toHaveBeenCalled()
  })
})

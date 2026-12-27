// "No internet connection" over a link that reads as up: not on Android's word alone (a PC on this phone's own hotspot answers without what Android calls a
// network), and soon when the PC does not answer (airplane mode).

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const client = vi.hoisted(() => ({
  connectionState: 'connected',
  heard: new Set<() => void>(),
  getAgents: vi.fn<() => Promise<unknown[]>>(),
}))
vi.mock('../api/clientFactory', () => ({
  agentClient: {
    get connectionState() {
      return client.connectionState
    },
    onConnectionStateChange: (cb: () => void) => {
      client.heard.add(cb)
      cb()
      return () => client.heard.delete(cb)
    },
    getAgents: () => client.getAgents(),
  },
}))

import { phoneState } from '../slots/settings/phoneLink/testing/phoneLinkState'
import { ANSWER_WITHIN_MS, installNetworkCheck } from './networkCheck'
import { usePhoneLinkStore } from './phoneLinkStore'

const silent = () => usePhoneLinkStore.getState().pcSilent
let version = 0
const online = (word: boolean | null) => usePhoneLinkStore.getState().receive(phoneState({ version: ++version, online: word }))
const connection = (state: string) => {
  client.connectionState = state
  for (const cb of [...client.heard]) cb()
}
const wait = (ms: number) => vi.advanceTimersByTimeAsync(ms)
let answer = (_: unknown[]) => {}
let release = () => {}

beforeEach(() => {
  vi.useFakeTimers()
  usePhoneLinkStore.setState({ link: null, pcSilent: false })
  client.connectionState = 'connected'
  client.getAgents.mockReset().mockImplementation(() => new Promise(resolve => (answer = resolve)))
  online(true)
  release = installNetworkCheck()
})
afterEach(() => {
  release()
  vi.useRealTimers()
  vi.restoreAllMocks()
})

describe('Android reports no network while the link reads as up', () => {
  it('a PC that answers is proof enough, however long Android keeps saying so', async () => {
    client.getAgents.mockResolvedValue([])
    online(false)
    await wait(ANSWER_WITHIN_MS * 10)
    online(false)
    expect(silent()).toBe(false)
    expect(client.getAgents).toHaveBeenCalledTimes(1)
  })

  it('a silent PC counts after its time; an answer that comes later takes it back', async () => {
    online(false)
    await wait(ANSWER_WITHIN_MS - 1)
    expect(silent()).toBe(false)
    await wait(1)
    expect(silent()).toBe(true)
    answer([])
    await wait(0)
    expect(silent()).toBe(false)
  })

  it('a question that could not be sent is no answer', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    client.getAgents.mockRejectedValue(new Error('closed'))
    online(false)
    await wait(ANSWER_WITHIN_MS)
    expect(silent()).toBe(true)
  })

  it.each<[string, () => void]>([
    ['the network comes back', () => online(true)],
    ['the link is lost', () => connection('reconnecting')],
    ['the page lets go', () => release()],
  ])('it ends when %s, and the time of an old question says nothing any more', async (_name, end) => {
    online(false)
    end()
    await wait(ANSWER_WITHIN_MS)
    expect(silent()).toBe(false)
    if (_name === 'the page lets go') return
    connection('connected')
    online(true)
    online(false)
    await wait(ANSWER_WITHIN_MS)
    expect(silent()).toBe(true)
    end()
    expect(silent()).toBe(false)
  })
})

it('asks nothing while Android sees a network, has not said yet, or the link is down', async () => {
  online(null)
  connection('reconnecting')
  online(false)
  await wait(ANSWER_WITHIN_MS)
  expect(client.getAgents).not.toHaveBeenCalled()
  expect(silent()).toBe(false)
})

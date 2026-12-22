// ADR-0491 decision 1: a set is acknowledged once its popup is on screen in a visible window — never while it waits, never
//   without a token. ADR-0503 d2: an empty set acknowledges nothing (the daemon records a changed one itself).

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const busCommand = vi.hoisted(() => vi.fn(async (_name: string, _args: unknown): Promise<unknown> => ({ recorded: true })))
vi.mock('../api/clientFactory', () => ({ agentClient: { busCommand } }))

import { BusCommandError } from '../api/agentClient'
import {
  acknowledgeShown,
  dismissLaunchNotice,
  mountLaunchNoticeHost,
  queueLaunchNotices,
  showPendingLaunchNotices,
  useLaunchNoticeQueue,
} from './launchNoticeQueue'

const ROW = { code: 'missing-item-skipped', args: { item: 'team/a.md', via: [] }, line: null, text: 'Notice: …' }
const OTHER = { code: 'folder-listing-partial', args: { folder: 'D:/big' }, line: null, text: 'Notice: …' }

let visibility: DocumentVisibilityState = 'visible'
let unmount: () => void = () => {}

function shown(): string[] {
  return useLaunchNoticeQueue.getState().entries.map((e) => e.agentId)
}
function waiting(): string[] {
  return useLaunchNoticeQueue.getState().pending.map((e) => e.agentId)
}
async function settled(): Promise<void> {
  await Promise.resolve()
  await Promise.resolve()
}

beforeEach(() => {
  busCommand.mockReset()
  busCommand.mockImplementation(async () => ({ recorded: true }))
  visibility = 'visible'
  Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => visibility })
  useLaunchNoticeQueue.setState({ pending: [], entries: [], hosts: 0 })
  unmount = mountLaunchNoticeHost()
})
afterEach(() => {
  unmount()
  delete (document as { visibilityState?: unknown }).visibilityState
  vi.restoreAllMocks()
})

describe('queueLaunchNotices', () => {
  it('rows go on screen in a visible window with a host; none is acknowledged until the popup reports it shown', () => {
    queueLaunchNotices('a1', [ROW], 'tok')
    expect(shown()).toEqual(['a1'])
    expect(useLaunchNoticeQueue.getState().entries[0].token).toBe('tok')
    expect(busCommand).not.toHaveBeenCalled()
  })

  it('a hidden window keeps them waiting, unacknowledged, until it is visible again', () => {
    visibility = 'hidden'
    queueLaunchNotices('a1', [ROW], 'tok')
    expect(waiting()).toEqual(['a1'])
    expect(shown()).toEqual([])
    visibility = 'visible'
    showPendingLaunchNotices()
    expect(waiting()).toEqual([])
    expect(shown()).toEqual(['a1'])
    expect(busCommand).not.toHaveBeenCalled()
  })

  it('without a mounted host they wait; mounting one shows them', () => {
    unmount()
    queueLaunchNotices('a1', [ROW], 'tok')
    expect(waiting()).toEqual(['a1'])
    unmount = mountLaunchNoticeHost()
    expect(shown()).toEqual(['a1'])
  })

  it('an empty set acknowledges nothing, even with a token, and drops a set still waiting for that agent', () => {
    visibility = 'hidden'
    queueLaunchNotices('a1', [ROW], 'old')
    queueLaunchNotices('a1', [], 'tok')
    expect(waiting()).toEqual([])
    expect(busCommand).not.toHaveBeenCalled()
  })

  // ADR-0503 d2: rendered but never displayed (hidden by the fold or a modal) is as out of date as waiting; displayed may stay.
  it("an empty set takes the agent's rendered popup off unless it was displayed; other agents' popups stay", () => {
    queueLaunchNotices('a1', [ROW], 'tok-1')
    queueLaunchNotices('a2', [ROW], 'tok-2')
    queueLaunchNotices('a3', [OTHER], null)
    expect(shown()).toEqual(['a1', 'a2', 'a3'])
    acknowledgeShown(useLaunchNoticeQueue.getState().entries[1])
    queueLaunchNotices('a1', [], null)
    queueLaunchNotices('a2', [], null)
    expect(shown()).toEqual(['a2', 'a3'])
  })

  it('a displayed popup replaced by a newer set that was not displayed is dropped by an empty set', () => {
    queueLaunchNotices('a1', [ROW], 'tok-1')
    acknowledgeShown(useLaunchNoticeQueue.getState().entries[0])
    queueLaunchNotices('a1', [OTHER], 'tok-2')
    queueLaunchNotices('a1', [], null)
    expect(shown()).toEqual([])
  })

  it('no token, or a token that is not a string: nothing is acknowledged, and nothing at all happens for no rows', () => {
    queueLaunchNotices('a1', [ROW], null)
    queueLaunchNotices('a2', [ROW], undefined as unknown as null)
    queueLaunchNotices('a3', [], undefined as unknown as null)
    expect(shown()).toEqual(['a1', 'a2'])
    for (const entry of useLaunchNoticeQueue.getState().entries) acknowledgeShown(entry)
    expect(busCommand).not.toHaveBeenCalled()
  })

  it('one popup per agent: a later set replaces its rows in place with a new revision and token', () => {
    queueLaunchNotices('a1', [ROW], 't1')
    queueLaunchNotices('a2', [ROW], null)
    const first = useLaunchNoticeQueue.getState().entries[0]
    queueLaunchNotices('a1', [OTHER], 't2')
    const entries = useLaunchNoticeQueue.getState().entries
    expect(entries.map((e) => [e.agentId, e.notices, e.token])).toEqual([
      ['a1', [OTHER], 't2'],
      ['a2', [ROW], null],
    ])
    expect(entries[0].revision).toBeGreaterThan(first.revision)
  })

  it('dismiss takes only that agent off the screen', () => {
    queueLaunchNotices('a1', [ROW], null)
    queueLaunchNotices('a2', [ROW], null)
    dismissLaunchNotice('a1')
    expect(shown()).toEqual(['a2'])
  })
})

describe('acknowledgeShown', () => {
  it('sends the token by agent id while the entry is on screen; nothing for an entry without one', () => {
    let onScreenAtSend: string[] = []
    busCommand.mockImplementation(async () => {
      onScreenAtSend = shown()
      return { recorded: true }
    })
    queueLaunchNotices('a1', [ROW], 'tok')
    const entry = useLaunchNoticeQueue.getState().entries[0]
    acknowledgeShown(entry)
    acknowledgeShown({ ...entry, token: null })
    expect(busCommand).toHaveBeenCalledTimes(1)
    expect(busCommand).toHaveBeenCalledWith('agent.noticesShown', { target: 'a1', token: 'tok' })
    expect(onScreenAtSend).toEqual(['a1'])
  })

  it('the answer is only logged: a failure is a warning; NOT_FOUND and recorded false are info; nothing throws', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    const info = vi.spyOn(console, 'info').mockImplementation(() => {})
    for (const agent of ['a1', 'a2', 'a3']) queueLaunchNotices(agent, [ROW], 'tok')
    const [a1, a2, a3] = useLaunchNoticeQueue.getState().entries
    busCommand.mockRejectedValueOnce(new Error('link down'))
    acknowledgeShown(a1)
    busCommand.mockRejectedValueOnce(new BusCommandError({ code: 'NOT_FOUND', message: 'no such agent' }))
    acknowledgeShown(a2)
    busCommand.mockResolvedValueOnce({ recorded: false })
    acknowledgeShown(a3)
    await settled()
    expect(warn).toHaveBeenCalledWith('[launchNotices] agent.noticesShown failed agent=a1 error=Error')
    expect(info).toHaveBeenCalledWith('[launchNotices] agent.noticesShown failed agent=a2 error=NOT_FOUND')
    expect(info).toHaveBeenCalledWith('[launchNotices] agent.noticesShown not recorded agent=a3')
    expect(warn).toHaveBeenCalledTimes(1)
  })
})

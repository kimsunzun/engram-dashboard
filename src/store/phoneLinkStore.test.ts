// The phone's side of the link as the page holds it: which of two states stands, and changes of the methods that must not undo each other.

import { beforeEach, describe, expect, it, vi } from 'vitest'

import type { PhoneLinkMethods } from '../../src-tauri/bindings/PhoneLinkMethods'
import type { PhoneLinkState } from '../../src-tauri/bindings/PhoneLinkState'

const shell = vi.hoisted(() => ({ invoke: vi.fn(), changed: null as ((e: { payload: unknown }) => void) | null, stopped: 0 }))
vi.mock('@tauri-apps/api/core', () => ({ invoke: shell.invoke }))
vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(async (name: string, cb: (e: { payload: unknown }) => void) => {
    if (name === 'phone-link-changed') shell.changed = cb
    return () => (shell.stopped += 1)
  }),
}))

import { listen } from '@tauri-apps/api/event'

import { phoneState } from '../slots/settings/phoneLink/testing/phoneLinkState'
import { changePhoneMethods, hasNoPc, installPhoneLink, usePhoneLinkStore } from './phoneLinkStore'

const link = () => usePhoneLinkStore.getState().link
const settle = async () => {
  for (let i = 0; i < 20; i++) await Promise.resolve()
}

beforeEach(() => {
  shell.invoke.mockReset()
  shell.stopped = 0
  usePhoneLinkStore.setState({ link: null })
})

describe('receiving', () => {
  it('drops a state older than the one shown', () => {
    const { receive } = usePhoneLinkStore.getState()
    receive(phoneState({ version: 5, failed_tries: 2 }))
    receive(phoneState({ version: 4, failed_tries: 1 }))
    expect(link()?.failed_tries).toBe(2)
    receive(phoneState({ version: 6, failed_tries: 3 }))
    expect(link()?.failed_tries).toBe(3)
  })

  it('an event that overtakes the first read wins over it, and the release ends the listening', async () => {
    let answer = (_: PhoneLinkState) => {}
    shell.invoke.mockImplementation(() => new Promise(resolve => (answer = resolve)))
    const release = installPhoneLink()
    await settle()
    expect(shell.invoke).toHaveBeenCalledWith('phone_link_state')
    shell.changed!({ payload: phoneState({ version: 3, pc: null }) })
    answer(phoneState({ version: 2 }))
    await settle()
    expect(link()?.version).toBe(3)
    expect(hasNoPc(usePhoneLinkStore.getState())).toBe(true)
    release()
    expect(shell.stopped).toBe(1)
  })
})

it('a refused listening is tried again before the state is read', async () => {
  vi.useFakeTimers()
  const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
  try {
    vi.mocked(listen).mockRejectedValueOnce(new Error('not ready'))
    shell.invoke.mockResolvedValue(phoneState({ version: 1 }))
    const release = installPhoneLink()
    await vi.advanceTimersByTimeAsync(0)
    expect(shell.invoke).not.toHaveBeenCalled()
    await vi.advanceTimersByTimeAsync(200)
    expect(link()?.version).toBe(1)
    shell.changed!({ payload: phoneState({ version: 2 }) })
    expect(link()?.version).toBe(2)
    release()
    expect(shell.stopped).toBe(1)
  } finally {
    warn.mockRestore()
    vi.useRealTimers()
  }
})

it('a change of one method goes after the one before it and keeps what that set; a refused one does not stop the next', async () => {
  let kept: PhoneLinkMethods = { lan: false, relay_on: false, relay: 'default' }
  let version = 1
  const waiting: (() => void)[] = []
  shell.invoke.mockImplementation(
    (_name: string, args: { methods: PhoneLinkMethods }) =>
      new Promise(resolve =>
        waiting.push(() => {
          kept = args.methods
          resolve(phoneState({ version: ++version, methods: kept }))
        }),
      ),
  )
  usePhoneLinkStore.setState({ link: phoneState({ methods: kept }) })
  const both = Promise.all([changePhoneMethods({ lan: true }), changePhoneMethods({ relay_on: true })])
  await settle()
  expect(waiting).toHaveLength(1)
  waiting[0]()
  await settle()
  waiting[1]()
  await both
  expect(kept).toEqual({ lan: true, relay_on: true, relay: 'default' })

  shell.invoke.mockRejectedValueOnce('not a URL')
  await expect(changePhoneMethods({ relay: 'x' })).rejects.toBe('not a URL')
  const next = changePhoneMethods({ lan: false })
  await settle()
  waiting[2]()
  expect((await next).methods.lan).toBe(false)
})

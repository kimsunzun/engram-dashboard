import { act, cleanup, renderHook } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { useCopyResult } from './useCopyResult'

const writeText = vi.fn(async (_text: string) => {})

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
  vi.stubGlobal('navigator', { ...navigator, clipboard: { writeText } })
  vi.spyOn(console, 'warn').mockImplementation(() => {})
})
afterEach(() => {
  cleanup()
  writeText.mockReset()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
  vi.useRealTimers()
})

const mount = () => {
  const hook = renderHook(() => useCopyResult('test'))
  return { ...hook, copy: (text = 'text') => act(async () => hook.result.current.copy(text)), said: () => hook.result.current.result }
}
const pass = (ms: number) => act(() => void vi.advanceTimersByTime(ms))

it.each<['copied' | 'failed', () => Promise<void>]>([
  ['copied', async () => {}],
  ['failed', async () => Promise.reject(new Error('refused (test)'))],
])('says %s for 1.5 s; a second copy says it for the whole time again', async (outcome, clipboard) => {
  writeText.mockImplementation(clipboard)
  const { copy, said } = mount()
  expect(said()).toBeNull()
  await copy('the id')
  expect(writeText).toHaveBeenCalledWith('the id')
  expect(said()).toBe(outcome)
  pass(1000)
  await copy()
  pass(1499)
  expect(said()).toBe(outcome)
  pass(1)
  expect(said()).toBeNull()
})

it('leaves no timer when its control goes, also when the copy is answered after that', async () => {
  const shown = mount()
  await shown.copy()
  expect(vi.getTimerCount()).toBe(1)
  shown.unmount()
  expect(vi.getTimerCount()).toBe(0)

  let answer = () => {}
  writeText.mockImplementation(() => new Promise<void>(resolve => (answer = resolve)))
  const waiting = mount()
  await waiting.copy()
  waiting.unmount()
  await act(async () => answer())
  expect(vi.getTimerCount()).toBe(0)
})

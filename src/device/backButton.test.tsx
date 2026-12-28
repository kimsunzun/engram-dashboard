import { cleanup, render } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

const native = vi.hoisted(() => ({
  /** The page's listener, as the activity sees it. */
  listener: null as null | (() => void),
  asked: 0,
  added: 0,
  invoke: vi.fn(async () => undefined),
  adding: Promise.resolve(),
}))
vi.mock('@tauri-apps/api/app', () => ({
  onBackButtonPress: async (handler: () => void) => {
    native.asked += 1
    await native.adding
    native.added += 1
    native.listener = handler
    return { unregister: async () => void (native.listener = null) }
  },
}))
vi.mock('@tauri-apps/api/core', () => ({ invoke: native.invoke }))

import { installBackButton } from './backButton'
import { useBackLayer } from './backLayers'

function Layer({ answer }: { answer: () => void }) {
  useBackLayer(answer)
  return null
}

let stop = () => {}
beforeEach(() => {
  native.listener = null
  native.asked = 0
  native.added = 0
  native.adding = Promise.resolve()
  native.invoke.mockClear()
  document.documentElement.dataset.device = 'phone'
})
afterEach(() => {
  cleanup()
  stop()
  delete document.documentElement.dataset.device
})

it('listens only while a layer is open, and hands Back to it', async () => {
  stop = installBackButton()
  const answer = vi.fn()
  const { unmount } = render(<Layer answer={answer} />)
  await vi.waitFor(() => expect(native.listener).not.toBeNull())
  native.listener!()
  expect(answer).toHaveBeenCalledTimes(1)
  unmount()
  await vi.waitFor(() => expect(native.listener).toBeNull())
  expect(native.invoke).not.toHaveBeenCalled()
})

it('a layer that closes while its listener is being added leaves none behind', async () => {
  let added = () => {}
  native.adding = new Promise(resolve => {
    added = resolve
  })
  stop = installBackButton()
  const { unmount } = render(<Layer answer={() => {}} />)
  await vi.waitFor(() => expect(native.asked).toBe(1))
  unmount()
  added()
  await vi.waitFor(() => expect(native.added).toBe(1))
  await vi.waitFor(() => expect(native.listener).toBeNull())
})

it('a press that finds no layer any more sends the app to the background', async () => {
  stop = installBackButton()
  const { unmount } = render(<Layer answer={() => {}} />)
  await vi.waitFor(() => expect(native.listener).not.toBeNull())
  const press = native.listener!
  unmount()
  press()
  expect(native.invoke).toHaveBeenCalledWith('app_to_background')
})

it('does nothing on a PC', async () => {
  delete document.documentElement.dataset.device
  stop = installBackButton()
  render(<Layer answer={() => {}} />)
  expect(native.asked).toBe(0)
})

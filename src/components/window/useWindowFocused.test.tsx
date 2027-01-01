// ADR-0599

import { act, cleanup, renderHook } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'

interface Target {
  kind: string
  label: string
}
const listeners = vi.hoisted(() => new Map<string, { handler: (e: { payload: unknown }) => void; target?: Target }>())
vi.mock('@tauri-apps/api/event', () => ({
  listen: async (event: string, handler: (e: { payload: unknown }) => void, options?: { target?: Target }) => {
    listeners.set(event, { handler, target: options?.target })
    return () => listeners.delete(event)
  },
}))
vi.mock('@tauri-apps/api/core', () => ({ invoke: async () => undefined }))
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ label: 'light-1' }) }))

import { useWindowFocused } from './useWindowFocused'

const tell = (event: string) => act(() => listeners.get(event)!.handler({ payload: null }))

/** The hook with its listeners registered; `said` = every value it gave, in order. */
async function start(activated: boolean | undefined) {
  const said: boolean[] = []
  const hook = renderHook(
    (props: { activated: boolean | undefined }) => {
      const focused = useWindowFocused(props.activated)
      if (said[said.length - 1] !== focused) said.push(focused)
      return focused
    },
    { initialProps: { activated } },
  )
  await act(async () => {})
  return { ...hook, said }
}

afterEach(() => {
  cleanup()
  vi.restoreAllMocks()
})

describe('useWindowFocused', () => {
  it('follows the events Tauri sends this window, and lets go of them', async () => {
    const { result, unmount } = await start(true)
    // Tauri sends them to a target of this kind only.
    for (const event of ['tauri://focus', 'tauri://blur']) expect(listeners.get(event)!.target).toEqual({ kind: 'Window', label: 'light-1' })
    tell('tauri://blur')
    expect(result.current).toBe(false)
    tell('tauri://focus')
    expect(result.current).toBe(true)
    unmount()
    expect([...listeners.keys()]).toEqual([])
  })

  it('a window opened for a person is never without the focus on the way, though the page has none while the window is hidden', async () => {
    vi.spyOn(document, 'hasFocus').mockReturnValue(false)
    const { rerender, said } = await start(undefined)
    rerender({ activated: true })
    tell('tauri://focus')
    expect(said).toEqual([true])
  })

  it('a window that comes up without the focus has none until it gets it, without an event', async () => {
    const { result, rerender } = await start(undefined)
    rerender({ activated: false })
    expect(result.current).toBe(false)
    tell('tauri://focus')
    expect(result.current).toBe(true)
  })

  it('an event that came before the view was read is the newer one', async () => {
    const { result, rerender } = await start(undefined)
    tell('tauri://focus')
    rerender({ activated: false })
    expect(result.current).toBe(true)
  })
})

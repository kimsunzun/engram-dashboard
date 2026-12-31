// `window.zoomIn` · `window.zoomOut` · `window.zoomReset` (ADR-0578): what each asks the shell and answers, and when the zoom box shows (ADR-0589). Their keys: `keymap/defaultShortcuts.test.ts`; the steps are the shell's.

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const invoke = vi.hoisted(() => vi.fn(async (_cmd: string, _args?: unknown): Promise<unknown> => ({ percent: 110, default_percent: 100, changed: true })))
vi.mock('@tauri-apps/api/core', () => ({ invoke, Channel: class {} }))
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => vi.fn()) }))

import './zoomCommands'
import { windowFrame, type WindowFrame } from '../components/layout/dock/windowFrame'
import { useZoomPercentStore } from '../store/zoomPercentStore'
import { run, runAsHuman } from './registry'

beforeEach(() => {
  invoke.mockClear()
  useZoomPercentStore.setState({ shown: null })
})
afterEach(() => {
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

describe('the zoom commands', () => {
  it.each([
    ['window.zoomIn', 'in'],
    ['window.zoomOut', 'out'],
    ['window.zoomReset', 'reset'],
  ])('%s asks the shell for the step and answers the zoom there is now', async (id, step) => {
    expect(await run(id)).toEqual({ percent: 110, default_percent: 100, changed: true })
    expect(invoke).toHaveBeenCalledExactlyOnceWith('zoom_window', { step })
  })

  it.each(['window.zoomIn', 'window.zoomOut', 'window.zoomReset'])('%s by a person shows the box, each time anew', async id => {
    await runAsHuman(id)
    const first = useZoomPercentStore.getState().shown
    expect(first).not.toBeNull()
    await runAsHuman(id)
    expect(useZoomPercentStore.getState().shown).not.toBe(first)
  })

  it('the box gets the scale of the screen as it was before the zoom', async () => {
    let zoom = 1.1
    vi.spyOn(windowFrame, 'current').mockImplementation(() => ({ zoom }) as WindowFrame)
    vi.stubGlobal('devicePixelRatio', 1.5 * 1.1)
    invoke.mockImplementationOnce(async () => {
      // The page has the new zoom, the shell's word of it is still to come.
      vi.stubGlobal('devicePixelRatio', 1.5 * 1.25)
      return { percent: 125, default_percent: 100, changed: true }
    })
    await runAsHuman('window.zoomIn')
    expect(useZoomPercentStore.getState().shown?.scale).toBeCloseTo(1.5)
    zoom = 1.25
    await runAsHuman('window.zoomIn')
    expect(useZoomPercentStore.getState().shown?.scale).toBeCloseTo(1.5)
  })

  it('nothing shows where nothing changed, nor for an agent that runs the command', async () => {
    invoke.mockResolvedValueOnce({ percent: 500, default_percent: 100, changed: false })
    await runAsHuman('window.zoomIn')
    expect(useZoomPercentStore.getState().shown).toBeNull()
    await run('window.zoomIn')
    expect(useZoomPercentStore.getState().shown).toBeNull()
  })

  it("a phone's refusal comes back with its reason", async () => {
    invoke.mockRejectedValueOnce('the window cannot be zoomed on a phone')
    await expect(run('window.zoomIn')).rejects.toThrow('[window.zoomIn] the window cannot be zoomed on a phone')
  })
})

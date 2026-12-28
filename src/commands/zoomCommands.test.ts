// `window.zoomIn` · `window.zoomOut` · `window.zoomReset` (ADR-0578): what each asks the shell and answers. Their keys: `keymap/defaultShortcuts.test.ts`; the levels are the shell's.

import { beforeEach, describe, expect, it, vi } from 'vitest'

const invoke = vi.hoisted(() => vi.fn(async (_cmd: string, _args?: unknown): Promise<unknown> => ({ level: 1, percent: 120 })))
vi.mock('@tauri-apps/api/core', () => ({ invoke, Channel: class {} }))
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => vi.fn()) }))

import './zoomCommands'
import { run } from './registry'

beforeEach(() => invoke.mockClear())

describe('the zoom commands', () => {
  it.each([
    ['window.zoomIn', 'in'],
    ['window.zoomOut', 'out'],
    ['window.zoomReset', 'reset'],
  ])('%s asks the shell for the step and answers the level there is now', async (id, step) => {
    expect(await run(id)).toEqual({ level: 1, percent: 120 })
    expect(invoke).toHaveBeenCalledExactlyOnceWith('zoom_window', { step })
  })

  it("a phone's refusal comes back with its reason", async () => {
    invoke.mockRejectedValueOnce('the window cannot be zoomed on a phone')
    await expect(run('window.zoomIn')).rejects.toThrow('[window.zoomIn] the window cannot be zoomed on a phone')
  })
})
